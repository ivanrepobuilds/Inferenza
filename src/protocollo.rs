// Shared comparison protocol for Windows and Colab measurements.

/// Typical request used for scoring: 512 tokens read and 128 written.
const TOKENS_READ: f64 = 512.0;
const TOKENS_WRITTEN: f64 = 128.0;
/// Differences up to and including this threshold are treated as noise.
pub const GUADAGNO_MINIMO: f64 = 0.03;

/// Estimated seconds for the typical request, from two speeds in tokens/s.
pub fn secondi(read: f64, write: f64) -> f64 {
    TOKENS_READ / read + TOKENS_WRITTEN / write
}

pub fn mediana(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    if n == 0 {
        f64::NAN
    } else if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

/// Changing the identifier on every request avoids measuring the prompt cache.
pub fn prompt(identifier: &str) -> String {
    let mut text = format!("{identifier}\n");
    for i in 0..16 {
        text.push_str(&format!(
            "Note {i}: the warehouse records every delivery, checks quantities, and reports errors to the supervisor.\n"
        ));
    }
    text.push_str("Explain in detail how to organize this warehouse.");
    text
}

/// Ollama reports durations in nanoseconds.
pub fn velocita(response: &serde_json::Value, tokens: &str, duration: &str) -> Result<f64, String> {
    let t = response[tokens].as_u64().unwrap_or(0);
    let d = response[duration].as_u64().unwrap_or(0);
    if t == 0 || d == 0 {
        return Err(format!("Ollama did not return {tokens}/{duration}"));
    }
    Ok(t as f64 / (d as f64 / 1e9))
}

pub const DOMANDE: &[(&str, &str)] = &[
    ("What is 17 + 26? Reply with the number only.", "43"),
    ("What is 9 times 7? Reply with the number only.", "63"),
    (
        "What is the capital of Australia? Reply with the name only.",
        "canberra",
    ),
    (
        "Translate the Italian word 'finestra' into English. Reply with one word.",
        "window",
    ),
    (
        "Complete the series: 2, 4, 8, 16, ... Reply with the number only.",
        "32",
    ),
    (
        "In Rust, which keyword makes a variable mutable? Reply with one word.",
        "mut",
    ),
    (
        "If all cats are animals and Micio is a cat, is Micio an animal? Reply yes or no.",
        "yes",
    ),
    (
        "Write the word 'rome' backwards. Reply with one word.",
        "emor",
    ),
];

pub fn corretta(response: &str, expected: &str) -> bool {
    // The eight questions ask for a single value. Keep signs, decimal
    // separators, and extra words, which can change the meaning.
    let lower = response.trim().to_lowercase();
    let text = lower
        .strip_prefix("the answer is ")
        .or_else(|| lower.strip_prefix("answer:"))
        .or_else(|| lower.strip_prefix("la risposta è "))
        .or_else(|| lower.strip_prefix("risposta:"))
        .unwrap_or(&lower)
        .trim_end_matches(['.', '!'])
        .trim();
    let value = [
        ("**", "**"),
        ("`", "`"),
        ("\"", "\""),
        ("'", "'"),
        ("«", "»"),
        ("“", "”"),
    ]
    .into_iter()
    .find_map(|(open, close)| text.strip_prefix(open)?.strip_suffix(close))
    .unwrap_or(text);
    value.trim().trim_end_matches(['.', '!']) == expected
}

pub fn migliora(new: f64, current: f64) -> bool {
    current.is_finite() && new > 0.0 && new < current * (1.0 - GUADAGNO_MINIMO)
}

/// Requires a gain above the threshold and quality at least as high on the same question count.
pub fn conferma(
    before: f64,
    after: f64,
    q_before: (usize, usize),
    q_after: (usize, usize),
) -> bool {
    migliora(after, before) && q_before.1 > 0 && q_before.1 == q_after.1 && q_after.0 >= q_before.0
}
