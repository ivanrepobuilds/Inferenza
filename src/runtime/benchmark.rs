use super::*;
use crate::protocollo::{self, DOMANDE};

fn rate(v: &Value, key: &str) -> Result<f64> {
    v[key]
        .as_f64()
        .filter(|n| n.is_finite() && *n > 0.)
        .ok_or_else(|| format!("Missing or invalid timing: {key}"))
}

pub(super) fn completion(
    s: &Session,
    stop: &Stop,
    text: &str,
    limit: u32,
) -> Result<(String, Value)> {
    let body = json!({"model":s.alias,"messages":[{"role":"user","content":text}],"temperature":0,"seed":42,"max_tokens":limit,
        "chat_template_kwargs":{"enable_thinking":false},"cache_prompt":false,"stream":true,"stream_options":{"include_usage":true}});
    let mut answer = String::new();
    let mut first = None;
    let start = Instant::now();
    let result = s.client.chat_llama(&body, stop, |chunk| {
        if !chunk.is_empty() {
            first.get_or_insert_with(|| start.elapsed().as_secs_f64());
        }
        answer.push_str(chunk);
    });
    let elapsed = start.elapsed().as_secs_f64();
    s.check()?;
    let v = result.map_err(|_| "Incomplete SSE chat response")?;
    let first = first.ok_or("Missing first text token")?;
    Ok((
        answer,
        json!({"ttft_s":first,"wall_s":elapsed,"timings":v["timings"],"usage":v["usage"]}),
    ))
}

#[derive(Clone)]
struct Trial {
    cfg: Settings,
    seconds: f64,
    correct: usize,
    raw: Value,
}

fn emit(task: &Task, stage: &str, c: &Settings, mut row: Value) {
    row["config"] = c.json();
    row["state"] = json!(stage);
    row["unix_s"] = json!(now());
    (task.report)(row);
}
fn trial(t: &Task, c: &Settings, stage: &str, full: bool) -> Result<Trial> {
    let s = Session::start(t, c, new_key()?, if full { 240 } else { 100 })?;
    let (a, warm) = completion(&s, t.stop, DOMANDE[0].0, 8)?;
    let mut quality = vec![protocollo::corretta(&a, DOMANDE[0].1)];
    let prompt="A small town has a library, a bakery, three schools, and a railway station. The council plans to renovate the library and add a new public reading room. Give a detailed plan for the renovation in five numbered steps. Start with the first step.";
    let (_, timed) = completion(&s, t.stop, prompt, if full { 48 } else { 16 })?;
    let timing = &timed["timings"];
    let pp = rate(timing, "prompt_per_second")?;
    let tg = rate(timing, "predicted_per_second")?;
    let seconds = protocollo::secondi(pp, tg);
    if full {
        for (q, a) in &DOMANDE[1..] {
            let (answer, _) = completion(&s, t.stop, q, 12)?;
            quality.push(protocollo::corretta(&answer, a));
        }
    }
    s.check()?;
    s.client.salute()?;
    let stats = s.stats();
    let valid = verified(&stats, c)
        && timing["predicted_n"].as_u64() == Some(if full { 48 } else { 16 })
        && timing["cache_n"].as_u64().unwrap_or(0) == 0
        && timing["prompt_n"].as_u64().unwrap_or_default() >= 40;
    let correct = quality.iter().filter(|b| **b).count();
    let raw = json!({"config":c.json(),"first_request":warm,"resident":timed,"prompt_tps":pp,"generation_tps":tg,"estimated_s":seconds,
        "quality":quality,"valid":valid,"stats":stats});
    emit(t, stage, c, raw.clone());
    if !valid {
        return Err("Unverified hardware, incomplete request or memory pressure".into());
    }
    Ok(Trial {
        cfg: c.clone(),
        seconds,
        correct,
        raw,
    })
}

pub(super) fn verified(v: &Value, c: &Settings) -> bool {
    v["min_free_bytes"]
        .as_u64()
        .is_some_and(|x| x >= config::ram_margin())
        && v["vulkan_error"] == false
        && v["truncated"] == false
        && v["actual_k"] == c.k
        && v["actual_v"] == c.v
        && (c.flash == "auto" || v["flash_enabled"] == (c.flash == "on"))
        && v["error"].is_null()
        && (if c.layers > 0 {
            v["offloaded"] == c.layers && v["peak_gpu_compute_pct"].as_f64().is_some_and(|x| x > 0.)
        } else {
            v["offloaded"].as_u64().unwrap_or(0) == 0
        })
}

fn screen(t: &Task, c: &Settings, trials: &mut Vec<Trial>) -> Result<()> {
    if t.stop.interrotto() {
        return Err("Stopped".into());
    }
    if trials.iter().any(|trial| trial.cfg == *c) {
        return Ok(());
    }
    // Scale *observed* KV only. Recurrent state, model buffers and shared
    // device memory are already reflected in available physical RAM.
    if let Some(measured) = trials
        .iter()
        .find(|r| r.cfg.layers == c.layers && r.cfg.k == "q4_0" && r.cfg.v == "q4_0")
    {
        let stats = &measured.raw["stats"];
        if let (Some(kv), Some(free)) = (stats["kv_mib"].as_f64(), stats["min_free_bytes"].as_u64())
        {
            // Conservative upper bound using the larger of the two ggml block widths.
            let width = |kind: &str| match kind {
                "q4_0" => 18,
                "q8_0" => 34,
                _ => 64,
            };
            let factor = f64::from(width(&c.k).max(width(&c.v))) / 18.;
            let extra = (kv * (factor - 1.) * 1048576.).ceil() as u64;
            if extra > 0
                && free.saturating_sub(extra) < config::ram_margin().saturating_add(128 << 20)
            {
                emit(
                    t,
                    "skipped",
                    c,
                    json!({"message":"Predicted KV growth may breach RAM margin","additional_bytes_upper_estimate":extra,"measured_free_bytes":free}),
                );
                return Ok(());
            }
        }
    }
    match trial(t, c, "screening", false) {
        Ok(v) => trials.push(v),
        Err(e) => {
            emit(t, "rejected", c, json!({"error":e}));
            if e.contains("RAM")
                || e.contains("suspended")
                || e.contains("Another")
                || e.contains("Time budget")
                || e.contains("busy")
                || t.stop.interrotto()
            {
                return Err(e);
            }
        }
    }
    Ok(())
}
fn pick(rows: &[Trial], gpu: Option<bool>) -> Option<&Trial> {
    rows.iter()
        .filter(|r| r.correct > 0 && gpu.is_none_or(|v| v == (r.cfg.layers > 0)))
        .min_by(|a, b| a.seconds.total_cmp(&b.seconds))
}

fn variants(base: &Settings, axis: usize) -> Vec<Settings> {
    let mut variants = Vec::new();
    let mut add = |c| variants.push(c);
    match axis {
        0 => {
            for threads in [2, 4, 6, 8] {
                add(Settings {
                    threads,
                    ..base.clone()
                })
            }
        }
        1 => {
            for batch in [32, 64, 128, 256, 512] {
                add(Settings {
                    batch,
                    ubatch: base.ubatch.min(batch),
                    ..base.clone()
                })
            }
        }
        2 => {
            for ubatch in [16, 32, 64, 128] {
                if ubatch <= base.batch {
                    add(Settings {
                        ubatch,
                        ..base.clone()
                    })
                }
            }
        }
        3 => {
            for (k, v) in [
                ("q4_0", "q4_0"),
                ("q8_0", "q8_0"),
                ("q8_0", "q4_0"),
                ("f16", "f16"),
                ("f16", "q8_0"),
            ] {
                add(Settings {
                    k: k.into(),
                    v: v.into(),
                    ..base.clone()
                })
            }
        }
        _ => {
            for flash in ["auto", "off", "on"] {
                // Quantized V requires flash attention on this backend.
                let (k, v) = if flash == "off" {
                    ("f16".into(), "f16".into())
                } else {
                    (base.k.clone(), base.v.clone())
                };
                add(Settings {
                    flash: flash.into(),
                    k,
                    v,
                    ..base.clone()
                })
            }
        }
    }
    variants
}
fn compare(scores: [(f64, usize); 4]) -> (f64, f64, bool) {
    let before = (scores[0].0 + scores[3].0) / 2.;
    let after = (scores[1].0 + scores[2].0) / 2.;
    let gate = |a: usize, b: usize| {
        protocollo::conferma(
            scores[a].0,
            scores[b].0,
            (scores[a].1, DOMANDE.len()),
            (scores[b].1, DOMANDE.len()),
        ) && scores[b].1 > 0
    };
    let confirmed = gate(0, 1) && gate(3, 2) && protocollo::migliora(after, before);
    (before, after, confirmed)
}

// Recheck the resident timings and both independent quality comparisons.
// JSON round trips may shift a floating-point result by a few ulps.
pub(super) fn evidence(saved: &Value) -> Option<()> {
    let a = Settings::parse(&saved["baseline"]).ok()?;
    let b = Settings::parse(&saved["config"]).ok()?;
    let rows = saved["abba"].as_array()?;
    if a == b || a.context != b.context || rows.len() != 4 {
        return None;
    }
    let close = |value: &Value, n: f64| {
        value
            .as_f64()
            .is_some_and(|x| (x - n).abs() <= 1e-9 * n.abs().max(1.))
    };
    let mut minimum = u64::MAX;
    let mut scores = [(0., 0); 4];
    for (i, cfg) in [&a, &b, &b, &a].into_iter().enumerate() {
        let row = &rows[i];
        let stats = &row["stats"];
        let timings = &row["resident"]["timings"];
        let answers = row["quality"].as_array()?;
        if row["valid"] != true
            || row["config"] != cfg.json()
            || !verified(stats, cfg)
            || stats["server_context"] != cfg.context
            || timings["predicted_n"] != 48
            || timings["prompt_n"].as_u64()? < 40
            || timings["cache_n"].as_u64().unwrap_or(0) != 0
            || answers.len() != DOMANDE.len()
            || !answers.iter().all(Value::is_boolean)
        {
            return None;
        }
        let pp = rate(timings, "prompt_per_second").ok()?;
        let tg = rate(timings, "predicted_per_second").ok()?;
        let seconds = protocollo::secondi(pp, tg);
        if !close(&row["prompt_tps"], pp)
            || !close(&row["generation_tps"], tg)
            || !close(&row["estimated_s"], seconds)
        {
            return None;
        }
        minimum = minimum.min(stats["min_free_bytes"].as_u64()?);
        scores[i] = (
            seconds,
            answers.iter().filter(|v| v.as_bool() == Some(true)).count(),
        );
    }
    let (before, after, confirmed) = compare(scores);
    (confirmed
        && close(&saved["before_s"], before)
        && close(&saved["after_s"], after)
        && close(&saved["gain_pct"], 100. * (1. - after / before))
        && saved["min_free_bytes"] == minimum
        && saved["quality"] == json!([scores[1].1, scores[2].1]))
    .then_some(())
}

fn confirm(t: &Task, a: &Settings, b: &Settings) -> Result<Value> {
    let suspended = sistema::suspended_ms()?;
    let mut rows = Vec::new();
    for (stage, c) in [("A1", a), ("B1", b), ("B2", b), ("A2", a)] {
        rows.push(trial(t, c, stage, true)?);
        if sistema::suspended_ms()?.saturating_sub(suspended) > 1000 {
            return Err("System suspended during comparison. Profile preserved.".into());
        }
    }
    let (before, after, confirmed) =
        compare(std::array::from_fn(|i| (rows[i].seconds, rows[i].correct)));
    let summary = json!({"state":"comparison","baseline":a.json(),"config":b.json(),"confirmed":confirmed,
        "before_s":before,"after_s":after,"gain_pct":100.*(1.-after/before),"unix_s":now(),
        "quality":[rows[1].correct,rows[2].correct],"min_free_bytes":rows.iter().filter_map(|r|r.raw["stats"]["min_free_bytes"].as_u64()).min(),
        "abba":rows.iter().map(|r|r.raw.clone()).collect::<Vec<_>>()});
    (t.report)(summary.clone());
    Ok(summary)
}
pub(super) fn search(t: &Task, base: &Settings, deep: bool, fixed_layers: bool) -> Result<Value> {
    let mut rows = Vec::new();
    let all = t
        .file
        .blocchi
        .and_then(|n| u32::try_from(n.checked_add(1)?).ok())
        .unwrap_or(28);
    let mut misses = 0;
    let mut tried = Vec::new();
    for layers in [base.layers, 0, 4, 8, 12, 16, 20, 24, 28, all] {
        if tried.contains(&layers)
            || layers > all
            || (fixed_layers && layers != 0 && layers != base.layers)
        {
            continue;
        }
        tried.push(layers);
        let mut c = base.clone();
        c.layers = layers;
        c.device = if layers == 0 {
            "cpu".into()
        } else if base.layers == 0 {
            "Vulkan0".into()
        } else {
            base.device.clone()
        };
        let n = rows.len();
        screen(t, &c, &mut rows)?;
        if layers > 0 {
            if rows.len() == n {
                misses += 1
            } else {
                misses = 0
            }
            if misses >= 2 && tried.contains(&0) {
                break;
            }
        }
    }
    if deep {
        for gpu in [false, true] {
            if let Some(winner) = pick(&rows, Some(gpu)) {
                for c in variants(&winner.cfg, 0) {
                    screen(t, &c, &mut rows)?;
                }
            }
        }
        for axis in 1..5 {
            let winner = &pick(&rows, None).ok_or("No validated candidate")?.cfg;
            for c in variants(winner, axis) {
                screen(t, &c, &mut rows)?;
            }
        }
    }
    let b = &pick(&rows, None).ok_or("No validated candidate")?.cfg;
    let a = pick(&rows, Some(b.layers == 0))
        .or_else(|| rows.iter().find(|r| r.cfg != *b && r.correct > 0))
        .ok_or("No comparator")?;
    confirm(t, &a.cfg, b)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_pair_must_improve_without_quality_loss() {
        assert!(compare([(100., 7), (96., 7), (90., 8), (100., 8)]).2);
        assert!(!compare([(100., 7), (97., 7), (90., 8), (100., 8)]).2);
        assert!(!compare([(100., 7), (96., 7), (90., 7), (100., 8)]).2);
    }
    #[test]
    fn hardware_and_pressure_are_gates() {
        let c = Settings::reference();
        let valid = json!({"min_free_bytes":u64::MAX,"truncated":false,"vulkan_error":false,"offloaded":12,"peak_gpu_compute_pct":20.,"actual_k":"q4_0","actual_v":"q4_0","flash_enabled":true});
        assert!(verified(&valid, &c));
        for (field, val) in [
            ("offloaded", json!(0)),
            ("actual_k", json!("f16")),
            ("truncated", json!(true)),
            ("min_free_bytes", json!(0)),
            ("peak_gpu_compute_pct", Value::Null),
            ("vulkan_error", json!(true)),
        ] {
            let mut v = valid.clone();
            v[field] = val;
            assert!(!verified(&v, &c), "{field}");
        }
    }
    #[test]
    fn variants_are_bounded_and_valid() {
        let base = Settings::reference();
        let grid: Vec<_> = (0..5).flat_map(|axis| variants(&base, axis)).collect();
        assert!(grid.len() < 30);
        assert!(grid.iter().all(|c| c.validate().is_ok()));
        assert!(grid.iter().any(|c| c.k != c.v));
        assert!(grid.iter().any(|c| c.flash == "off"));
    }
}
