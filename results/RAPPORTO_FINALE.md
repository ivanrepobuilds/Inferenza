# Inferenza 0.2.0-beta.1 • Rapporto finale

27 dicembre 2026 · Prove su Windows 11 x64

**Esito.** Sul PC provato, per questa coppia modello e backend, il profilo Hermes confermato usa tutta la Vega 8. La richiesta residente da 64 token in ingresso e 48 in uscita ha richiesto il **19,03% di tempo in meno** rispetto al profilo CPU finalista. La prova multiturno di Hermes ha evidenziato due errori di contenuto. Per ora è opportuno limitarsi a testo con supervisione umana.

## Confronto delle configurazioni

| Voce | Beta 0.1.0-beta.1 | Esperimento precedente | 0.2.0-beta.1 ottimizzata |
| --- | --- | --- | --- |
| Modalità | Chat diretta con nuovo processo a ogni invio, ottimizzatore Ollama separato | llama-server avviato separatamente per Hermes | Server persistente condiviso da GUI e CLI, un modello, uno slot |
| Hardware | CPU predefinita per GGUF, dispositivo selezionabile | Vega 8, 12 layer richiesti, 4 thread | Vega 8, 33/33 verificati, 8 thread |
| Batch / micro batch | Parametri della chat, nessuna misura equivalente | 128 / 64 | 128 / 32 |
| Cache K/V e Flash | Dipendono dal backend | Q4_0 / Q4_0, attiva | Q8_0 / Q8_0, attiva |
| Contesto | Chat iniziale 4.096, adattamento fino a 16.384 | 64.000 configurati | 64.000 configurati, recupero verificato con 2.045 in ingresso |
| Hermes, domanda singola | Nessuna prova omogenea | 686 + 57 token, risposta 43 | 731 + 56 token, risposta 43 |
| Elaborazione / generazione | Dato assente | 19,09 / 3,90 token/s | 36,02 / 6,15 token/s |
| Tempo motore | Dato assente | 50,30 s riferiti | 29,23 s misurati, 43,91 s lato Hermes |
| RAM libera in quella prova | Dato assente | 1,93–2,15 GiB osservati | Minimo 1,74 GiB |
| Picco GPU Compute | Dato assente | 86% in un campione | 100% nel processo |

Una prova singola per colonna sperimentale, con prompt e risposte di lunghezza diversa. Non si può ricavare da questa tabella un guadagno confermato sulla beta o sull’esperimento storico. La riproduzione separata a 12 layer ha restituito 43 con 741 + 53 token, 19,20 / 2,85 token/s, 56,86 s motore, 73,04 s client e 1,15 GiB liberi al minimo. [Prove Hermes](HERMES_INTEGRATION.md).

## 1. Funzioni implementate

Server locale autenticato, selezione CPU/Vulkan, misure riproducibili, ricerca progressiva, controlli delle risorse, gestione dei profili e comandi di avvio, stato, copia chiave e arresto. La GUI mantiene logo, stile e Figtree. La sezione Server mostra configurazione e telemetria, permette di copiare URL e chiave, rigenerarla a server fermo e avviare le due ottimizzazioni interrompibili. Tutto il nuovo codice applicativo è Rust. Nessuna dipendenza aggiunta.

## 2. Architettura finale

La GUI egui delega le attività lunghe a un thread di lavoro. La CLI utilizza lo stesso modulo `runtime`. Un mutex di sessione riserva il modello e un Job Object di Windows controlla i processi figli. Il client verifica il proprietario della porta prima di inviare la chiave. Le richieste esterne arrivano direttamente a llama-server sul loopback. Il supervisore controlla memoria, salute e telemetria e consente un riavvio controllato. Il layer Vulkan esistente è attivo solo nei figli interessati. [Audit](SYSTEM_AUDIT.md) e [Vulkan](../docs/VULKAN.md).

## 3. Modifiche rispetto alla beta

La chat diretta mantiene il proprio ciclo per singolo invio. Server aggiunge una sessione persistente. Le prove e il cambio motore richiedono il rilascio esplicito di eventuali modelli personali. L’eseguibile grafico si chiama `inferenza-ui.exe` per evitare la collisione fra maiuscole e minuscole su Windows. Rimangono disponibili `ottimizzatore.exe` e i vecchi profili Ollama. I sette profili del runtime sono separati. Solo `hermes` ha una conferma locale, gli altri sei hanno impostazioni iniziali documentate.

## 4. Migliore CPU verificata

Ryzen 5 3500U, 8 thread, nessun layer sulla GPU, batch 128, micro batch 64, K e V Q4_0, Flash attiva e contesto 64.000. Media di due avvii di conferma con 16,33 token/s in ingresso e 5,91 in generazione. È la finalista CPU della ricerca progressiva. Le combinazioni non provate possono dare risultati diversi.

## 5. Migliore iGPU verificata

Vulkan0 Radeon Vega 8, 33/33 inclusa l’uscita, 8 thread, 128/32, K e V Q8_0, Flash attiva, 64.000, uno slot, repack e fit automatico disattivati. Media di due avvii con 29,58 e 6,40 token/s. Il profilo locale in `%LOCALAPPDATA%\Inferenza\profiles` è associato a SHA-256 del GGUF, versione e componenti del backend e identità hardware. Un aggiornamento del solo driver richiede una nuova misura manuale.

## 6. Confronto CPU e iGPU

| Misura | CPU A1 / A2 | Vega B1 / B2 |
| --- | ---: | ---: |
| Caricamento, s | 14,77 / 14,51 | 8,84 / 15,58 |
| Primo testo con modello residente, s | 4,07 / 3,82 | 2,32 / 2,11 |
| Durata residente, s | 11,970 / 11,817 | 10,494 / 8,765 |
| Generazione, token/s | 5,95 / 5,88 | 5,75 / 7,06 |
| Risposte esatte | 7/8 e 7/8 | 7/8 e 7/8 |

Nel [primo confronto a quattro thread](CPU_VS_IGPU.md) la CPU generava più velocemente. Anche in B1 la generazione è inferiore ad A1. La Vega ha prevalso nei tempi complessivi della richiesta mista. Cambiano anche cache e micro batch.

## 7. Guadagno confermato

In ordine A–B–B–A, la media della durata effettiva residente è scesa da 11,893 a 9,630 s, con riduzioni del 12,33% e 25,82% nelle due coppie. La media equivale alla mediana per due campioni. L’indice usato per il salvataggio, `512 / velocità_prompt + 128 / velocità_generazione`, è sceso da 53,032 a 37,548 s. La riduzione del **29,20% è una proiezione**, distinta dal **19,03% misurato**. Soglia del 3% superata in entrambe le coppie, qualità invariata sul test, RAM sopra il margine, nessun ripiego rilevato. [Protocollo, variabilità ed esclusioni](BENCHMARK_RESULTS.md).

## 8. Contesto massimo verificato

Il GGUF dichiara 262.144 token. Il server ha confermato 64.000. Il test di recupero ha raggiunto **2.045 token in ingresso e 12 in uscita**. Recuperati tutti e tre gli identificatori a inizio, centro e fine con Q4 e Q8. Con Q8 il primo testo è arrivato dopo 76,03 s. La stima del solo ingresso a 4.096 era 152,24 s, oltre il limite sperimentale di 120 s. Le lunghezze superiori restano da verificare. [Contesto](LONG_CONTEXT_REPORT.md).

## 9. Contesto consigliato per Hermes

Hermes Agent 0.16.0 richiede 64.000 token reali configurati. Su questo PC conviene iniziare con circa **1.000 token effettivi complessivi in ingresso**, comprese istruzioni di sistema e cronologia. Il primo testo a questa lunghezza ha richiesto circa 31–35 s con Q8. Se il margine di memoria è insufficiente, usare un altro client con una finestra ridotta. Non dichiarare una capacità superiore a quella del server.

## 10. Consumo RAM

Windows vede 9,93 GiB. Nel confronto finale sono rimasti almeno 1.012,5 MiB liberi, contro una soglia di 700 MiB. Sulla Vega il minimo è stato 1,09 GiB. I picchi Vega erano 3,98 GiB di working set, 5,52 GiB di memoria privata impegnata e 2,91 GiB GPU condivisi. Le grandezze si sovrappongono e non vanno sommate. La cache Q8 occupa 1.062,5 MiB contro 562,5 MiB Q4, oltre a 50,25 MiB ricorrenti. Le letture di pagine includono file mappati. [Analisi memoria](MEMORY_ANALYSIS.md).

## 11. Qualità e stabilità

L’ottava domanda, inversione della parola inglese `rome`, ha fallito il controllo esatto in tutti i passaggi. Hermes ha risposto correttamente alla somma singola, recuperato la parola fra turni nella seconda prova, gestito l’interruzione e risposto 63 dopo il riavvio. La suite più rigorosa ha fallito due verifiche su cinque. Il modello ha sbagliato la somma unita all’istruzione di memoria e ha omesso il termine finale richiesto nel testo da 103 parole. Il primo tentativo aveva anche dato un richiamo vuoto. L’integrazione richiede supervisione. Nessun comando o strumento del modello è stato eseguito.

## 12. Risultati dei test

Formattazione, Clippy con avvisi trattati come errori, 100 test automatici e build GNU release con lockfile superati. Tre test storici dipendenti dall’hardware sono rimasti esclusi dalla suite automatica. Le [prove API reali](API_COMPATIBILITY.md) hanno verificato autenticazione, alias, SSE, parametri, errori, cancellazione e due richieste concorrenti con un solo slot. Lo schema sintetico forzato ha prodotto una chiamata valida senza esecuzione. Verificati anche la ripartenza dopo arresto simulato, il rifiuto della vecchia chiave dopo nuova sessione e lo stop durante caricamento in 0,40 s. Il backend risponde a `/health` senza chiave sul solo loopback. Elenco modelli e chat richiedono la chiave.

## 13. Problemi aperti

Una sola macchina e due ripetizioni per finalista. Mancano prove di durata, ciclo completo di inattività e risveglio, collaudo grafico manuale su più dispositivi e verifica a pieno contesto. Le varianti F16 e Flash disattivata sono state escluse per memoria. La prova 64/64 è scaduta durante una sospensione e non ha un risultato. Un controllo temporaneo del thread limita la sospensione automatica durante le misure e scarta quelle interrotte. Nessuna modifica al piano energetico, ai driver o al paging. La correzione della codifica e dell’ambiente ha eliminato i segnali diagnostici Python nella ripetizione, senza prova certa della causa originaria.

## 14. Avviare il server

Estrarre lo ZIP in una cartella nuova. Servono il backend locale con le proprie librerie e il GGUF già installato. Lasciare liberi il modello e la porta. Dalla cartella estratta avviare PowerShell.

```powershell
.\inferenza.exe models
.\inferenza.exe serve --profile hermes --model "hf.co/mradermacher/Huihui-Qwen3.5-4B-abliterated-GGUF:Q4_K_M"
```

Il comando rimane in primo piano. Se il nome a catalogo cambia, usare quello restituito da `models`. In un secondo terminale usare `.\inferenza.exe status` e `.\inferenza.exe copy-key`. Terminare con `.\inferenza.exe stop`. In alternativa aprire Server nella GUI, selezionare Hermes Agent e Automatic, quindi Start. Senza profilo confermato corrispondente l’avvio automatico parte da CPU. La porta predefinita è 8080, distinta da 11435 per i test e 11434 per Ollama. [Guida API](../docs/API.md).

## 15. Collegare Hermes

Impostare in un profilo temporaneo isolato `HERMES_HOME` il provider `custom`, base URL `http://127.0.0.1:8080/v1`, modello `inferenza-local`, chiave copiata dalla sessione, contesto 64.000 e il solo toolset vuoto `context_engine`. Seguire la [configurazione completa](../docs/HERMES.md) per non scrivere nella configurazione personale o nella cronologia del terminale. Per riprodurre le verifiche automatiche fermare prima la produzione. La procedura crea e rimuove una propria cartella temporanea.
