use serde_json::Value;

pub const PREFIX: &str = "for (;;);";

const MOST_SAID: usize = 500;

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Payload(Value),
    Error(Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: Option<i64>,
    pub summary: Option<String>,
    pub description: Option<String>,
}

impl Error {
    pub fn as_api_body(&self) -> String {
        let said = [self.summary.as_deref(), self.description.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        serde_json::json!({ "message": said, "status": "fail" }).to_string()
    }
}

pub fn read(body: &str) -> Option<Answer> {
    let json = body.trim_start();
    let json = json.strip_prefix(PREFIX).unwrap_or(json);
    let Ok(Value::Object(mut fields)) = serde_json::from_str::<Value>(json) else {
        return None;
    };
    let named = |key: &str| {
        fields
            .get(key)
            .and_then(Value::as_str)
            .map(|said| cut(said).to_string())
    };
    let code = fields.get("error").and_then(Value::as_i64);
    let summary = named("errorSummary");
    let description = named("errorDescription");
    if code.is_some_and(|code| code != 0) || summary.is_some() || description.is_some() {
        return Some(Answer::Error(Error {
            code,
            summary,
            description,
        }));
    }
    match fields.remove("payload") {
        Some(payload) if !payload.is_null() => Some(Answer::Payload(payload)),
        _ => None,
    }
}

pub fn echoes(payload: &Value, vi: &str, si: &str) -> bool {
    payload.get("vi").and_then(Value::as_str) == Some(vi)
        && payload.get("si").and_then(Value::as_str) == Some(si)
}

fn cut(said: &str) -> &str {
    &said[..said.floor_char_boundary(MOST_SAID)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const ECHO: &str = r#"for (;;);{"__ar":1,"rid":"AbCdEfGhIjKlMnOp","payload":{"vi":"3100000000000000001","si":"f0123456789abcdef","d":{"c":0},"a":{"t":"s"}},"lid":"7000000000000000001"}"#;

    #[test]
    fn a_play_reports_answer_reads_as_the_echo_of_its_reel_and_play() {
        let Some(Answer::Payload(payload)) = read(ECHO) else {
            panic!("a payload")
        };
        assert!(echoes(&payload, "3100000000000000001", "f0123456789abcdef"));
        assert!(!echoes(
            &payload,
            "3100000000000000002",
            "f0123456789abcdef"
        ));
        assert!(!echoes(
            &payload,
            "3100000000000000001",
            "f0000000000000000"
        ));
        assert!(matches!(
            read(ECHO.strip_prefix(PREFIX).unwrap()),
            Some(Answer::Payload(_))
        ));
    }

    #[test]
    fn an_error_is_read_with_its_words_and_handed_to_the_apis_reading() {
        let body = r#"for (;;);{"__ar":1,"error":1390008,"errorSummary":"You're Temporarily Blocked","errorDescription":"Please wait a few minutes before you try again.","payload":null}"#;
        let Some(Answer::Error(error)) = read(body) else {
            panic!("an error")
        };
        assert_eq!(error.code, Some(1_390_008));
        let api = error.as_api_body();
        assert!(matches!(
            crate::error::classify(200, &api),
            crate::error::IgError::RateLimited
        ));
        let long = format!(
            r#"{{"error":1,"errorSummary":"{}"}}"#,
            "ø".repeat(MOST_SAID)
        );
        let Some(Answer::Error(error)) = read(&long) else {
            panic!("an error")
        };
        assert!(error.summary.unwrap().len() <= MOST_SAID);
    }

    #[test]
    fn what_is_not_an_answer_reads_as_none() {
        for body in [
            "",
            "for (;;);",
            "<html></html>",
            "for (;;);[]",
            r#"for (;;);{"__ar":1}"#,
            r#"for (;;);{"__ar":1,"payload":null}"#,
            r#"for (;;);{"__ar":1,"error":0,"payload":null}"#,
        ] {
            assert_eq!(read(body), None, "{body}");
        }
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(512) })]

            #[test]
            fn any_answer_is_read_without_a_panic(
                text in ".{0,400}",
                summary in ".{0,700}",
                code in any::<i64>(),
                vi in ".{0,30}",
            ) {
                let _ = read(&text);
                let _ = read(&format!("{PREFIX}{text}"));
                let failed = serde_json::json!({
                    "error": code,
                    "errorSummary": summary,
                    "payload": null,
                })
                .to_string();
                let Some(Answer::Error(error)) = read(&format!("{PREFIX}{failed}")) else {
                    return Err(TestCaseError::fail("an error"));
                };
                prop_assert!(error.summary.as_deref().is_some_and(|s| s.len() <= MOST_SAID));
                let _ = crate::error::classify(200, &error.as_api_body());
                let echoed = serde_json::json!({ "payload": { "vi": vi, "si": text } }).to_string();
                let Some(Answer::Payload(payload)) = read(&format!("{PREFIX}{echoed}")) else {
                    return Err(TestCaseError::fail("a payload"));
                };
                prop_assert!(echoes(&payload, &vi, &text));
            }
        }
    }
}
