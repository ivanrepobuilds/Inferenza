//! Layer Vulkan esplicito per driver legacy (es. AMD Radeon Vega 8 OEM 2020)
//! in cui `vkGetDeviceQueue2` restituisce `VK_NULL_HANDLE` anche con `flags == 0`.
//! Secondo la specifica Vulkan 1.1+, `vkGetDeviceQueue2` senza flag né `pNext`
//! equivale a `vkGetDeviceQueue`: il layer reindirizza la chiamata in modo trasparente.

use std::ffi::{c_char, c_void, CStr};
#[cfg(not(vulkan_cdylib))]
use std::fs;
#[cfg(not(vulkan_cdylib))]
use std::path::Path;
#[cfg(not(vulkan_cdylib))]
use std::process::Command;
use std::ptr;
use std::sync::Mutex;

pub const NOME_LAYER: &str = "VK_LAYER_INFERENZA_vega_queue_compat";
pub const NOME_DLL: &str = "vk_vega_compat.dll";
pub const NOME_MANIFIESTO: &str = "vk_layer_inferenza_vega_queue_compat.json";

/// DLL del layer compilata da `build.rs` nella cartella di output del crate.
/// Esclusa quando questo file è compilato come cdylib autonomo dal build script.
#[cfg(not(vulkan_cdylib))]
pub const DLL_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vk_vega_compat.dll"));

type PfnVoid = Option<unsafe extern "system" fn()>;
type PfnGetInstanceProcAddr = unsafe extern "system" fn(*mut c_void, *const c_char) -> PfnVoid;
type PfnGetDeviceProcAddr = unsafe extern "system" fn(*mut c_void, *const c_char) -> PfnVoid;
type PfnCreateInstance =
    unsafe extern "system" fn(*mut VkBaseOutStructure, *const c_void, *mut *mut c_void) -> i32;
type PfnCreateDevice = unsafe extern "system" fn(
    *mut c_void,
    *mut VkBaseOutStructure,
    *const c_void,
    *mut *mut c_void,
) -> i32;
type PfnDestroyDevice = unsafe extern "system" fn(*mut c_void, *const c_void);
type PfnGetDeviceQueue = unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void);
type PfnGetDeviceQueue2 =
    unsafe extern "system" fn(*mut c_void, *const VkDeviceQueueInfo2, *mut *mut c_void);
type PfnSetDeviceLoaderData = unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32;

#[repr(C)]
pub struct VkBaseOutStructure {
    pub s_type: u32,
    pub p_next: *mut VkBaseOutStructure,
}

#[repr(C)]
pub struct VkNegotiateLayerInterface {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub version: u32,
    pub gipa: Option<PfnGetInstanceProcAddr>,
    pub gdpa: Option<PfnGetDeviceProcAddr>,
    pub gpdpa: *const c_void,
}

#[repr(C)]
struct VkLayerInstanceLink {
    p_next: *mut VkLayerInstanceLink,
    next_gipa: PfnGetInstanceProcAddr,
    next_gpdpa: *const c_void,
}

#[repr(C)]
struct VkLayerInstanceCreateInfo {
    s_type: u32,
    p_next: *mut VkBaseOutStructure,
    function: u32,
    p_layer_info: *mut VkLayerInstanceLink,
}

#[repr(C)]
struct VkLayerDeviceLink {
    p_next: *mut VkLayerDeviceLink,
    next_gipa: PfnGetInstanceProcAddr,
    next_gdpa: PfnGetDeviceProcAddr,
}

#[repr(C)]
union DeviceCreateUnion {
    p_layer_info: *mut VkLayerDeviceLink,
    set_loader_data: PfnSetDeviceLoaderData,
}

#[repr(C)]
struct VkLayerDeviceCreateInfo {
    s_type: u32,
    p_next: *mut VkBaseOutStructure,
    function: u32,
    u: DeviceCreateUnion,
}

#[repr(C)]
pub struct VkDeviceQueueInfo2 {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub queue_family_index: u32,
    pub queue_index: u32,
}

#[derive(Clone, Copy)]
struct DispDispositivo {
    gdpa: PfnGetDeviceProcAddr,
    get_queue: Option<PfnGetDeviceQueue>,
    get_queue2: Option<PfnGetDeviceQueue2>,
    destroy: Option<PfnDestroyDevice>,
    set_loader_data: Option<PfnSetDeviceLoaderData>,
}

struct StatoLayer {
    ultima_gipa: Option<PfnGetInstanceProcAddr>,
    istanze: Vec<(usize, PfnGetInstanceProcAddr)>,
    dispositivi: Vec<(usize, DispDispositivo)>,
}

impl StatoLayer {
    const fn vuoto() -> Self {
        Self {
            ultima_gipa: None,
            istanze: Vec::new(),
            dispositivi: Vec::new(),
        }
    }

    fn trova_gipa(&self, istanza: *mut c_void) -> Option<PfnGetInstanceProcAddr> {
        let chiave = istanza as usize;
        self.istanze
            .iter()
            .rev()
            .find(|&&(k, _)| k == chiave)
            .map(|&(_, f)| f)
            .or(self.ultima_gipa)
    }

    fn trova_dispositivo(&self, device: *mut c_void) -> Option<DispDispositivo> {
        // Solo il dispositivo registrato per questo handle: usare l'ultimo
        // dispositivo visto manderebbe le funzioni al dispatch table sbagliato.
        let chiave = device as usize;
        self.dispositivi
            .iter()
            .rev()
            .find(|&&(k, _)| k == chiave)
            .map(|&(_, d)| d)
    }
}

static STATO: Mutex<StatoLayer> = Mutex::new(StatoLayer::vuoto());

fn blocca() -> std::sync::MutexGuard<'static, StatoLayer> {
    STATO.lock().unwrap_or_else(|e| e.into_inner())
}

unsafe fn pfn(indirizzo: *const ()) -> PfnVoid {
    if indirizzo.is_null() {
        None
    } else {
        // SAFETY: Option<extern "system" fn()> usa la rappresentazione nullable pointer.
        unsafe { std::mem::transmute::<*const (), PfnVoid>(indirizzo) }
    }
}

/// Risoluzione della coda: le richieste semplici (`flags == 0`, `p_next` nullo)
/// usano `vkGetDeviceQueue`, che per specifica equivale a `vkGetDeviceQueue2`;
/// le altre restano su `vkGetDeviceQueue2` senza ripieghi non equivalenti.
///
/// # Safety
/// `info` e `p_queue` devono essere puntatori validi quando non nulli; `device`
/// deve essere un handle `VkDevice` accettato dalle callback fornite.
pub unsafe fn risolvi_coda(
    device: *mut c_void,
    info: *const VkDeviceQueueInfo2,
    p_queue: *mut *mut c_void,
    get_queue: Option<PfnGetDeviceQueue>,
    get_queue2: Option<PfnGetDeviceQueue2>,
    set_loader_data: Option<PfnSetDeviceLoaderData>,
) {
    if info.is_null() || p_queue.is_null() {
        return;
    }
    // SAFETY: i puntatori non nulli sono garantiti dal chiamante Vulkan.
    unsafe {
        *p_queue = ptr::null_mut();
        let semplice = (*info).flags == 0 && (*info).p_next.is_null();
        if semplice {
            if let Some(gq) = get_queue {
                gq(
                    device,
                    (*info).queue_family_index,
                    (*info).queue_index,
                    p_queue,
                );
            }
            if (*p_queue).is_null() {
                if let Some(gq2) = get_queue2 {
                    gq2(device, info, p_queue);
                }
            }
        } else if let Some(gq2) = get_queue2 {
            gq2(device, info, p_queue);
        }
        if !(*p_queue).is_null() {
            if let Some(imposta) = set_loader_data {
                let _ = imposta(device, *p_queue);
            }
        }
    }
}

unsafe extern "system" fn create_instance(
    create_info: *mut VkBaseOutStructure,
    allocator: *const c_void,
    instance: *mut *mut c_void,
) -> i32 {
    const VK_ERROR_INITIALIZATION_FAILED: i32 = -3;
    if create_info.is_null() || instance.is_null() {
        return VK_ERROR_INITIALIZATION_FAILED;
    }
    // SAFETY: catena pNext costruita dal Vulkan Loader durante vkCreateInstance.
    unsafe {
        let mut cur = (*create_info).p_next;
        while !cur.is_null() {
            if (*cur).s_type == 47 {
                let info = cur.cast::<VkLayerInstanceCreateInfo>();
                if (*info).function == 0 && !(*info).p_layer_info.is_null() {
                    let gipa = (*(*info).p_layer_info).next_gipa;
                    (*info).p_layer_info = (*(*info).p_layer_info).p_next;
                    let Some(raw) = gipa(ptr::null_mut(), c"vkCreateInstance".as_ptr()) else {
                        return VK_ERROR_INITIALIZATION_FAILED;
                    };
                    let crea =
                        std::mem::transmute::<unsafe extern "system" fn(), PfnCreateInstance>(raw);
                    let esito = crea(create_info, allocator, instance);
                    if esito == 0 {
                        let mut s = blocca();
                        s.ultima_gipa = Some(gipa);
                        let k = *instance as usize;
                        s.istanze.retain(|&(id, _)| id != k);
                        s.istanze.push((k, gipa));
                    }
                    return esito;
                }
            }
            cur = (*cur).p_next;
        }
    }
    VK_ERROR_INITIALIZATION_FAILED
}

unsafe extern "system" fn create_device(
    phys_dev: *mut c_void,
    create_info: *mut VkBaseOutStructure,
    allocator: *const c_void,
    device: *mut *mut c_void,
) -> i32 {
    const VK_ERROR_INITIALIZATION_FAILED: i32 = -3;
    if create_info.is_null() || device.is_null() {
        return VK_ERROR_INITIALIZATION_FAILED;
    }
    // SAFETY: catena pNext costruita dal Vulkan Loader durante vkCreateDevice.
    unsafe {
        let mut link_opt: Option<(PfnGetInstanceProcAddr, PfnGetDeviceProcAddr)> = None;
        let mut set_data_opt = None;
        let mut cur = (*create_info).p_next;
        while !cur.is_null() {
            if (*cur).s_type == 48 {
                let info = cur.cast::<VkLayerDeviceCreateInfo>();
                if (*info).function == 0 && link_opt.is_none() && !(*info).u.p_layer_info.is_null()
                {
                    let nodo = (*info).u.p_layer_info;
                    link_opt = Some(((*nodo).next_gipa, (*nodo).next_gdpa));
                    (*info).u.p_layer_info = (*nodo).p_next;
                } else if (*info).function == 1 && set_data_opt.is_none() {
                    set_data_opt = Some((*info).u.set_loader_data);
                }
            }
            cur = (*cur).p_next;
        }
        let Some((gipa, gdpa)) = link_opt else {
            return VK_ERROR_INITIALIZATION_FAILED;
        };
        let Some(raw) = gipa(ptr::null_mut(), c"vkCreateDevice".as_ptr()) else {
            return VK_ERROR_INITIALIZATION_FAILED;
        };
        let crea = std::mem::transmute::<unsafe extern "system" fn(), PfnCreateDevice>(raw);
        let esito = crea(phys_dev, create_info, allocator, device);
        if esito == 0 {
            let dev = *device;
            let get_queue = gdpa(dev, c"vkGetDeviceQueue".as_ptr())
                .map(|f| std::mem::transmute::<unsafe extern "system" fn(), PfnGetDeviceQueue>(f));
            let get_queue2 = gdpa(dev, c"vkGetDeviceQueue2".as_ptr())
                .map(|f| std::mem::transmute::<unsafe extern "system" fn(), PfnGetDeviceQueue2>(f));
            let destroy = gdpa(dev, c"vkDestroyDevice".as_ptr())
                .map(|f| std::mem::transmute::<unsafe extern "system" fn(), PfnDestroyDevice>(f));
            let mut s = blocca();
            let k = dev as usize;
            s.dispositivi.retain(|&(id, _)| id != k);
            s.dispositivi.push((
                k,
                DispDispositivo {
                    gdpa,
                    get_queue,
                    get_queue2,
                    destroy,
                    set_loader_data: set_data_opt,
                },
            ));
        }
        esito
    }
}

unsafe extern "system" fn destroy_device(device: *mut c_void, allocator: *const c_void) {
    let destroy = {
        let mut s = blocca();
        let disp = s.trova_dispositivo(device);
        let k = device as usize;
        s.dispositivi.retain(|&(id, _)| id != k);
        disp.and_then(|d| d.destroy)
    };
    if let Some(f) = destroy {
        // SAFETY: delega al distruttore registrato per questo VkDevice.
        unsafe { f(device, allocator) };
    }
}

unsafe extern "system" fn get_device_queue2(
    device: *mut c_void,
    info: *const VkDeviceQueueInfo2,
    p_queue: *mut *mut c_void,
) {
    let Some(disp) = blocca().trova_dispositivo(device) else {
        if !p_queue.is_null() {
            // SAFETY: p_queue è fornito dal chiamante Vulkan.
            unsafe { *p_queue = ptr::null_mut() };
        }
        return;
    };
    // SAFETY: argomenti provenienti dal chiamante Vulkan per questo VkDevice.
    unsafe {
        risolvi_coda(
            device,
            info,
            p_queue,
            disp.get_queue,
            disp.get_queue2,
            disp.set_loader_data,
        );
    }
}

/// Entrypoint Vulkan `vkGetDeviceProcAddr` del layer.
///
/// # Safety
/// `p_name` deve essere una stringa C terminata da zero o un puntatore nullo.
#[cfg_attr(vulkan_cdylib, no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn vkGetDeviceProcAddr(
    device: *mut c_void,
    p_name: *const c_char,
) -> PfnVoid {
    if p_name.is_null() {
        return None;
    }
    // SAFETY: p_name è una stringa C valida fornita dal loader o dall'app.
    let nome = unsafe { CStr::from_ptr(p_name).to_bytes() };
    match nome {
        b"vkGetDeviceProcAddr" => return unsafe { pfn(vkGetDeviceProcAddr as *const ()) },
        b"vkGetDeviceQueue2" => return unsafe { pfn(get_device_queue2 as *const ()) },
        b"vkDestroyDevice" => return unsafe { pfn(destroy_device as *const ()) },
        _ => {}
    }
    let disp = blocca().trova_dispositivo(device)?;
    // SAFETY: inoltra la richiesta al livello successivo nella catena del device.
    unsafe { (disp.gdpa)(device, p_name) }
}

/// Entrypoint Vulkan `vkGetInstanceProcAddr` del layer.
///
/// # Safety
/// `p_name` deve essere una stringa C terminata da zero o un puntatore nullo.
#[cfg_attr(vulkan_cdylib, no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn vkGetInstanceProcAddr(
    instance: *mut c_void,
    p_name: *const c_char,
) -> PfnVoid {
    if p_name.is_null() {
        return None;
    }
    // SAFETY: p_name è una stringa C valida fornita dal loader o dall'app.
    let nome = unsafe { CStr::from_ptr(p_name).to_bytes() };
    match nome {
        b"vkGetInstanceProcAddr" => return unsafe { pfn(vkGetInstanceProcAddr as *const ()) },
        b"vkCreateInstance" => return unsafe { pfn(create_instance as *const ()) },
        b"vkCreateDevice" => return unsafe { pfn(create_device as *const ()) },
        b"vkGetDeviceProcAddr" => return unsafe { pfn(vkGetDeviceProcAddr as *const ()) },
        b"vkGetDeviceQueue2" => return unsafe { pfn(get_device_queue2 as *const ()) },
        b"vkDestroyDevice" => return unsafe { pfn(destroy_device as *const ()) },
        _ => {}
    }
    let gipa = blocca().trova_gipa(instance)?;
    // SAFETY: inoltra la richiesta al livello successivo dell'istanza.
    unsafe { gipa(instance, p_name) }
}

/// Negoziazione dell'interfaccia loader-layer Vulkan (versione 2).
///
/// # Safety
/// `p` deve puntare a una struttura `VkNegotiateLayerInterface` scrivibile.
#[cfg_attr(vulkan_cdylib, no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(
    p: *mut VkNegotiateLayerInterface,
) -> i32 {
    if p.is_null() {
        return -3;
    }
    // SAFETY: p è stato verificato non nullo.
    unsafe {
        if (*p).version > 2 {
            (*p).version = 2;
        }
        (*p).gipa = Some(vkGetInstanceProcAddr);
        (*p).gdpa = Some(vkGetDeviceProcAddr);
        (*p).gpdpa = ptr::null();
    }
    0
}

pub fn manifesto_json(nome_dll: &str) -> String {
    format!(
        "{{\n  \"file_format_version\": \"1.1.0\",\n  \"layer\": {{\n    \"name\": \"{NOME_LAYER}\",\n    \"type\": \"GLOBAL\",\n    \"library_path\": \".\\\\{nome_dll}\",\n    \"api_version\": \"1.3.0\",\n    \"implementation_version\": \"1\",\n    \"description\": \"Fallback vkGetDeviceQueue2 -> vkGetDeviceQueue for legacy Vulkan drivers\"\n  }}\n}}\n"
    )
}

#[cfg(not(vulkan_cdylib))]
fn unisci(
    separatore: char,
    esistente: Option<&std::ffi::OsStr>,
    nuovo: &str,
) -> std::ffi::OsString {
    let mut valore = esistente.map_or_else(std::ffi::OsString::new, std::ffi::OsString::from);
    if !valore.is_empty() {
        valore.push(separatore.to_string());
    }
    valore.push(nuovo);
    valore
}

/// Scrive DLL e manifesto del layer nella cartella indicata (operazione idempotente).
#[cfg(not(vulkan_cdylib))]
pub fn prepara_layer(cartella: &Path) -> Result<(), String> {
    fs::create_dir_all(cartella).map_err(|e| format!("Unable to create the layer folder: {e}"))?;
    let dll = cartella.join(NOME_DLL);
    let aggiornata = fs::read(&dll).map(|b| b == DLL_BYTES).unwrap_or(false);
    if !aggiornata {
        fs::write(&dll, DLL_BYTES).map_err(|e| format!("Unable to write the layer DLL: {e}"))?;
    }
    fs::write(cartella.join(NOME_MANIFIESTO), manifesto_json(NOME_DLL))
        .map_err(|e| format!("Unable to write the layer manifest: {e}"))?;
    Ok(())
}

/// Attiva il layer esplicito nel solo processo figlio, senza toccare l'ambiente
/// del processo padre: percorso di scoperta, richiesta esplicita per istanza
/// e abilitazione tramite loader, preservando i valori già presenti.
#[cfg(not(vulkan_cdylib))]
pub fn attiva(comando: &mut Command) -> Result<(), String> {
    let cartella = std::env::temp_dir().join("Inferenza").join("vulkan-layer");
    prepara_layer(&cartella)?;
    comando.env(
        "VK_LAYER_PATH",
        unisci(
            ';',
            std::env::var_os("VK_LAYER_PATH").as_deref(),
            &cartella.to_string_lossy(),
        ),
    );
    comando.env(
        "VK_INSTANCE_LAYERS",
        unisci(
            ';',
            std::env::var_os("VK_INSTANCE_LAYERS").as_deref(),
            NOME_LAYER,
        ),
    );
    comando.env(
        "VK_LOADER_LAYERS_ENABLE",
        unisci(
            ',',
            std::env::var_os("VK_LOADER_LAYERS_ENABLE").as_deref(),
            NOME_LAYER,
        ),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static CHIAMATE_Q1: AtomicUsize = AtomicUsize::new(0);
    static CHIAMATE_Q1_NULLA: AtomicUsize = AtomicUsize::new(0);
    static CHIAMATE_Q2: AtomicUsize = AtomicUsize::new(0);
    static CHIAMATE_Q2_OK: AtomicUsize = AtomicUsize::new(0);
    static TIMBRI_LOADER: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn finta_q1(
        _dev: *mut c_void,
        famiglia: u32,
        indice: u32,
        out: *mut *mut c_void,
    ) {
        CHIAMATE_Q1.fetch_add(1, Ordering::SeqCst);
        let valore = ((famiglia as usize + 1) << 8) | (indice as usize + 1);
        unsafe { *out = valore as *mut c_void };
    }

    unsafe extern "system" fn finta_q2_nulla(
        _dev: *mut c_void,
        _info: *const VkDeviceQueueInfo2,
        out: *mut *mut c_void,
    ) {
        CHIAMATE_Q2.fetch_add(1, Ordering::SeqCst);
        unsafe { *out = ptr::null_mut() };
    }

    unsafe extern "system" fn finta_q1_nulla(
        _dev: *mut c_void,
        _famiglia: u32,
        _indice: u32,
        out: *mut *mut c_void,
    ) {
        CHIAMATE_Q1_NULLA.fetch_add(1, Ordering::SeqCst);
        unsafe { *out = ptr::null_mut() };
    }

    unsafe extern "system" fn finta_q2_ok(
        _dev: *mut c_void,
        info: *const VkDeviceQueueInfo2,
        out: *mut *mut c_void,
    ) {
        CHIAMATE_Q2_OK.fetch_add(1, Ordering::SeqCst);
        // SAFETY: info è fornito dal chiamante di risolvi_coda nel test.
        let valore = unsafe {
            (((*info).queue_family_index as usize + 1) << 8) | ((*info).queue_index as usize + 1)
        };
        unsafe { *out = valore as *mut c_void };
    }

    unsafe extern "system" fn finto_timbro(_dev: *mut c_void, coda: *mut c_void) -> i32 {
        assert!(!coda.is_null());
        TIMBRI_LOADER.fetch_add(1, Ordering::SeqCst);
        0
    }

    #[test]
    fn usa_get_device_queue_diretta_senza_flag_e_non_ricade_con_flag() {
        CHIAMATE_Q1.store(0, Ordering::SeqCst);
        CHIAMATE_Q1_NULLA.store(0, Ordering::SeqCst);
        CHIAMATE_Q2.store(0, Ordering::SeqCst);
        CHIAMATE_Q2_OK.store(0, Ordering::SeqCst);
        TIMBRI_LOADER.store(0, Ordering::SeqCst);

        let info_standard = VkDeviceQueueInfo2 {
            s_type: 1000145003,
            p_next: ptr::null(),
            flags: 0,
            queue_family_index: 1,
            queue_index: 0,
        };
        let mut coda = ptr::null_mut();
        unsafe {
            risolvi_coda(
                std::ptr::dangling_mut::<c_void>(),
                &info_standard,
                &mut coda,
                Some(finta_q1),
                Some(finta_q2_nulla),
                Some(finto_timbro),
            );
        }
        assert_eq!(coda as usize, (2 << 8) | 1);
        assert_eq!(CHIAMATE_Q1.load(Ordering::SeqCst), 1);
        assert_eq!(CHIAMATE_Q2.load(Ordering::SeqCst), 0);
        assert_eq!(TIMBRI_LOADER.load(Ordering::SeqCst), 1);

        // Richiesta semplice: se la vecchia funzione lascia nullo, vale la nuova.
        coda = ptr::null_mut();
        unsafe {
            risolvi_coda(
                std::ptr::dangling_mut::<c_void>(),
                &info_standard,
                &mut coda,
                Some(finta_q1_nulla),
                Some(finta_q2_ok),
                Some(finto_timbro),
            );
        }
        assert_eq!(coda as usize, (2 << 8) | 1);
        assert_eq!(CHIAMATE_Q1_NULLA.load(Ordering::SeqCst), 1);
        assert_eq!(CHIAMATE_Q2_OK.load(Ordering::SeqCst), 1);
        assert_eq!(TIMBRI_LOADER.load(Ordering::SeqCst), 2);

        // Con flag la vecchia funzione non è equivalente: nessun ripiego.
        let info_con_flag = VkDeviceQueueInfo2 {
            flags: 1,
            queue_family_index: 2,
            queue_index: 1,
            ..info_standard
        };
        coda = ptr::null_mut();
        unsafe {
            risolvi_coda(
                std::ptr::dangling_mut::<c_void>(),
                &info_con_flag,
                &mut coda,
                Some(finta_q1),
                Some(finta_q2_nulla),
                Some(finto_timbro),
            );
        }
        assert!(coda.is_null());
        assert_eq!(CHIAMATE_Q2.load(Ordering::SeqCst), 1);
        assert_eq!(CHIAMATE_Q1.load(Ordering::SeqCst), 1);
        assert_eq!(TIMBRI_LOADER.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn manifesto_contiene_nome_layer_e_libreria() {
        let m = manifesto_json("vk_vega_compat.dll");
        let v: serde_json::Value = serde_json::from_str(&m).unwrap();
        assert_eq!(v["layer"]["name"], NOME_LAYER);
        assert_eq!(v["layer"]["library_path"], r".\vk_vega_compat.dll");
    }

    #[cfg(not(vulkan_cdylib))]
    #[test]
    fn unisci_preserva_i_valori_esistenti() {
        use std::ffi::OsString;
        assert_eq!(unisci(';', None, "nuovo"), OsString::from("nuovo"));
        assert_eq!(
            unisci(';', Some(std::ffi::OsStr::new("vecchio")), "nuovo"),
            OsString::from("vecchio;nuovo")
        );
        assert_eq!(
            unisci(',', Some(std::ffi::OsStr::new("a")), "b"),
            OsString::from("a,b")
        );
    }

    #[cfg(not(vulkan_cdylib))]
    #[test]
    fn prepara_scrive_dll_e_manifesto_ed_e_idempotente() {
        let cartella =
            std::env::temp_dir().join(format!("inferenza-vulkan-test-{}", std::process::id()));
        prepara_layer(&cartella).unwrap();
        prepara_layer(&cartella).unwrap();
        assert_eq!(std::fs::read(cartella.join(NOME_DLL)).unwrap(), DLL_BYTES);
        let manifesto = std::fs::read_to_string(cartella.join(NOME_MANIFIESTO)).unwrap();
        assert!(manifesto.contains(NOME_LAYER));
        let _ = std::fs::remove_dir_all(&cartella);
    }
}
