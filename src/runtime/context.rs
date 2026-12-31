use super::*;

// Use the actual tokenizer and chat template, including any system framing.
// A successful load says nothing about how many tokens were evaluated.
const RESERVE: u32 = 256;
const BUDGET: u64 = 120;
fn prompt(n: usize) -> String {
    let filler = " A blue train passed the quiet station.";
    format!("The first identifier is 317.{} The middle identifier is 582.{} The last identifier is 946. Copy the first, middle and last identifiers, in that order. Reply only with three numbers separated by spaces.",filler.repeat(n/2),filler.repeat(n-n/2))
}
fn tokens(client: Client, text: &str) -> Result<u32> {
    let body = json!({"messages":[{"role":"user","content":text}],"chat_template_kwargs":{"enable_thinking":false}});
    let template = client.local("/apply-template", Some(&body), 10)?;
    let full = template["prompt"].as_str().ok_or("Missing chat template")?;
    let tokenized = client.local(
        "/tokenize",
        Some(&json!({"content":full,"add_special":true,"parse_special":true})),
        10,
    )?;
    tokenized["tokens"]
        .as_array()
        .and_then(|a| u32::try_from(a.len()).ok())
        .ok_or_else(|| "Missing tokens".into())
}
fn make(client: Client, goal: u32) -> Result<(String, u32)> {
    let start = tokens(client, &prompt(0))?;
    let delta = tokens(client, &prompt(100))?.saturating_sub(start);
    if delta == 0 {
        return Err("Tokenizer did not report progress".into());
    }
    let mut n = (goal.saturating_sub(start) * 100 / delta) as usize;
    for _ in 0..8 {
        if n > 64000 {
            break;
        }
        let text = prompt(n);
        let count = tokens(client, &text)?;
        if count <= goal && goal - count <= 32 {
            return Ok((text, count));
        }
        if count > goal {
            n = n.saturating_sub(((count - goal) * 100).div_ceil(delta) as usize)
        } else {
            n += ((goal - count) * 100 / delta).max(1) as usize
        }
    }
    Err("Unable to size prompt safely".into())
}
fn retrieve(answer: &str) -> [bool; 3] {
    let parts = answer
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    [
        parts.first() == Some(&"317"),
        parts.get(1) == Some(&"582"),
        parts.get(2) == Some(&"946") && parts.len() == 3,
    ]
}
pub(super) fn probe(t: &Task, c: &Settings) -> Result<()> {
    let max = c
        .context
        .checked_sub(RESERVE)
        .ok_or("Context too small")?
        .min(64000 - RESERVE);
    let mut next = 0.;
    let mut prev = 0;
    for goal in [1024, 2048, 4096, 8192, 16384, 32768, 49152, max] {
        if goal > max || goal <= prev {
            continue;
        }
        if next > 0. && f64::from(goal) / next > BUDGET as f64 {
            (t.report)(
                json!({"state":"time_limit","next_target":goal,"estimated_prompt_s":f64::from(goal)/next,"budget_s":BUDGET,"config":c.json()}),
            );
            break;
        }
        let s = Session::start(t, c, new_key()?, BUDGET + 45)?;
        let (text, expected) = make(s.client, goal)?;
        let result = benchmark::completion(&s, t.stop, &text, 48);
        let (answer, raw) = match result {
            Ok(v) => v,
            Err(e) => {
                (t.report)(
                    json!({"state":"context_error","error":e,"config":c.json(),"target":goal,"stats":s.stats()}),
                );
                return Err(e);
            }
        };
        let observed = raw["usage"]["prompt_tokens"]
            .as_u64()
            .ok_or("Missing actual prompt count")?;
        let hits = retrieve(&answer);
        let stats = s.stats();
        let verified = observed.abs_diff(expected.into()) <= 2
            && observed <= max as u64
            && benchmark::verified(&stats, c)
            && hits == [true; 3]
            && stats["vulkan_error"] == false;
        (t.report)(
            json!({"state":"context","config":c.json(),"target":goal,"template_tokens":expected,"actual":observed,"reserve":RESERVE,"verified":verified,"hits":hits,"request":raw,"stats":stats,"unix_s":now()}),
        );
        if !verified || raw["wall_s"].as_f64().unwrap_or(f64::INFINITY) > BUDGET as f64 {
            break;
        }
        next = raw["timings"]["prompt_per_second"]
            .as_f64()
            .ok_or("No processing rate")?;
        prev = goal;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_ids_in_order() {
        assert_eq!(retrieve("317 582 946"), [true; 3]);
        assert_eq!(retrieve("317 582 947"), [true, true, false]);
        assert_ne!(retrieve("317 582 946 999"), [true; 3]);
        let text = prompt(1024);
        assert!(text.contains("582") && text.ends_with("spaces."));
    }
}
