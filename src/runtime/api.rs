//! Opt-in loopback probes. Only fixed prompts go in, only counters and checks
//! come out. The synthetic function has no implementation or dispatcher.
use super::*;
use std::sync::Barrier;

const CHAT: &str = "/v1/chat/completions";

fn request(alias: &str, text: &str, limit: u32) -> Value {
    json!({
        "model":alias, "messages":[{"role":"user","content":text}],
        "temperature":0.0, "seed":17, "top_p":1.0, "max_tokens":limit,
        "chat_template_kwargs":{"enable_thinking":false}
    })
}

fn error_shape(status: u16, body: &Value) -> Value {
    let e = &body["error"];
    json!({
        "http":status, "json_object":body.is_object(), "error_object":e.is_object(),
        "message_string":e["message"].is_string(), "type_string":e["type"].is_string(),
        "has_code":!e["code"].is_null()
    })
}

fn usage(body: &Value) -> Value {
    let u = &body["usage"];
    let p = u["prompt_tokens"].as_u64();
    let c = u["completion_tokens"].as_u64();
    let t = u["total_tokens"].as_u64();
    json!({
        "prompt_tokens":p, "completion_tokens":c, "total_tokens":t,
        "valid":matches!((p,c,t),(Some(p),Some(c),Some(t)) if p>0 && c>0 && p.checked_add(c)==Some(t))
    })
}

fn valid_tool(body: &Value) -> bool {
    let choice = &body["choices"][0];
    let calls = &choice["message"]["tool_calls"];
    let call = &calls[0];
    let f = &call["function"];
    choice["finish_reason"] == "tool_calls"
        && calls.as_array().is_some_and(|a| a.len() == 1)
        && call["id"].as_str().is_some_and(|s| !s.is_empty())
        && call["type"] == "function"
        && f["name"] == "mark"
        && f["arguments"]
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            == Some(json!({"code":"BLUE"}))
}

fn concurrent(client: Client, alias: &str) -> Result<Value> {
    let gate = Barrier::new(2);
    let start = Instant::now();
    let run = |expected: &str| {
        let body = request(
            alias,
            &format!("Reply with only the number {expected}."),
            12,
        );
        gate.wait();
        let begin = start.elapsed().as_secs_f64();
        let response = client.probe_json(CHAT, Some(&body), 60);
        let end = start.elapsed().as_secs_f64();
        let (status, body) = response.unwrap_or((0, Value::Null));
        let answer = body["choices"][0]["message"]["content"].as_str();
        let report = json!({
            "http": (status!=0).then_some(status), "start_s":begin, "end_s":end,
            "correct":status==200 && answer.map(str::trim)==Some(expected),
            "alias_echo":body["model"]==alias, "usage":usage(&body)
        });
        (begin, end, report)
    };
    thread::scope(|scope| {
        let first = thread::Builder::new()
            .spawn_scoped(scope, || run("41"))
            .map_err(ioerr)?;
        let b = run("53");
        let a = first.join().map_err(|_| "Concurrent probe failed")?;
        // Client intervals establish overlapping requests, not parallel decoding.
        Ok(json!({"client_overlap_s":(a.1.min(b.1)-a.0.max(b.0)).max(0.0), "clients":[a.2,b.2]}))
    })
}

pub(super) fn probe(s: &Session, stop: &Stop) -> Result<Value> {
    let check = || {
        if stop.interrotto() {
            return Err("Stopped".into());
        }
        s.check()
    };
    check()?;
    if s.client.porta() != config::test_port() {
        return Err("API checks require the test port".into());
    }
    let client = s.client;
    let post = |c: Client, body: &Value| {
        check()?;
        c.probe_json(CHAT, Some(body), 90)
            .map_err(|_| "API probe transport failure".to_owned())
    };
    let mut report = json!({});
    let mut wrong = s.key;
    wrong[0] ^= 1;
    let denied = Client::runtime(client.porta(), s.child.id(), Some(wrong));
    let answer = request(&s.alias, "What is 17 + 26? Reply with digits only.", 12);
    let (status, body) = post(denied, &answer)?;
    if status != 401 {
        return Err(format!(
            "Expected HTTP 401 with wrong credential, got {status}"
        ));
    }
    report["wrong_key"] = error_shape(status, &body);
    let (status, body) = post(
        client,
        &json!({"model":s.alias, "messages":{}, "max_tokens":1}),
    )?;
    report["invalid_messages"] = error_shape(status, &body);
    let slots = client.probe_json("/slots", None, 3).ok();
    report["slots"] = json!(slots.as_ref().and_then(|(_, v)| v.as_array()).map(Vec::len));

    let mut stream = answer.clone();
    stream["stream"] = json!(true);
    stream["stream_options"] = json!({"include_usage":true});
    let mut fragments = 0;
    let mut text = String::new();
    check()?;
    let result = client.chat_llama(&stream, stop, |chunk| {
        fragments += 1;
        if text.len() < 64 {
            text.push_str(chunk);
        }
    });
    check()?;
    report["sse"] = json!({
        "done":result.is_ok(), "content_events":fragments, "correct":text.trim()=="43",
        "usage":result.as_ref().ok().map(usage)
    });
    stream["messages"][0]["content"] = json!("Count aloud from 1 to 100 in order.");
    stream["max_tokens"] = json!(96);
    let cancel = Stop::default();
    let mut cancelled_at = None;
    let result = client.chat_llama(&stream, &cancel, |_| {
        cancelled_at = Some(Instant::now());
        cancel.interrompi();
    });
    let closed = cancelled_at.map(|t| t.elapsed().as_secs_f64());
    let (status, body) = post(client, &answer)?;
    report["cancel"] = json!({
        "first_content_interrupted":cancel.interrotto() && result.is_err(),
        "client_close_s":closed, "follow_up_http":status,
        "follow_up_correct":body["choices"][0]["message"]["content"].as_str().map(str::trim)==Some("43"),
        "follow_up_elapsed_s":cancelled_at.map(|t| t.elapsed().as_secs_f64()),
        "alias_echo":body["model"]==s.alias
    });

    let (status, body) = post(
        client,
        &request(&s.alias, "List numbers from 1 through 20.", 1),
    )?;
    report["generation"] = json!({
        "http":status, "temperature":0.0, "seed":17, "top_p":1.0, "max_tokens":1,
        "limit_observed":body["usage"]["completion_tokens"]==1 && body["choices"][0]["finish_reason"]=="length"
    });
    check()?;
    report["concurrency"] = concurrent(client, &s.alias)?;

    let mut tool = request(&s.alias, "Call mark with the code BLUE.", 80);
    tool["tools"] = json!([{"type":"function","function":{
        "name":"mark", "description":"Synthetic marker for schema validation.",
        "parameters":{"type":"object","properties":{"code":{"type":"string","enum":["BLUE"]}},
                      "required":["code"], "additionalProperties":false}
    }}]);
    tool["tool_choice"] = json!({"type":"function","function":{"name":"mark"}});
    let (status, body) = post(client, &tool)?;
    report["tool"] = json!({
        "http":status, "forced_schema_accepted":status==200 && body["choices"].is_array(),
        "valid_synthetic_call":status==200 && valid_tool(&body), "executed":false, "usage":usage(&body)
    });
    check()?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_schema_does_not_prove_a_valid_tool_call() {
        let mut v = json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[{
            "type":"function","id":"one","function":{"name":"mark","arguments":"{}"}
        }]}}]});
        assert!(!valid_tool(&v));
        v["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
            json!(r#"{"code":"BLUE"}"#);
        assert!(valid_tool(&v));
        v["choices"][0]["finish_reason"] = json!("length");
        assert!(!valid_tool(&v));
    }

    #[test]
    fn no_raw_error_or_usage_extensions_in_report() {
        let v = json!({"error":{"message":"private"},"usage":{"prompt_tokens":1,"private":true}});
        assert!(!error_shape(400, &v).to_string().contains("private"));
        assert!(!usage(&v).to_string().contains("private"));
        assert_eq!(usage(&v)["valid"], false);
    }
}
