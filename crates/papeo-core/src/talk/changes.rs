//! Só comentários de texto próprios, novamente lidos do servidor.
//! Sem contexto ou capacidade declarada, o leitor não oferece a operação.
use super::{b, is_own, n, s, Value};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Action {
    Inspect,
    Edit { text: String },
    Delete,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    pub room: String,
    pub id: i64,
    pub original: String,
    pub action: Action,
}

#[derive(Default, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Allowed {
    pub edit: bool,
    pub delete: bool,
}

fn feature(caps: &Value, name: &str) -> bool {
    caps["capabilities"]["spreed"]["features"]
        .as_array()
        .is_some_and(|features| features.iter().any(|f| f.as_str() == Some(name)))
}

pub fn can_inspect(caps: &Value) -> bool {
    feature(caps, "chat-get-context")
        && (feature(caps, "edit-messages") || feature(caps, "delete-messages"))
}

impl Change {
    pub fn valid(&self) -> bool {
        self.id > 0
            && super::valid_token(&self.room)
            && !self.original.trim().is_empty()
            && self.original.chars().count() < 32_000
            && match &self.action {
                Action::Edit { text } => {
                    !text.trim().is_empty()
                        && text != &self.original
                        && text.chars().count() <= 32_000
                }
                _ => true,
            }
    }

    pub fn allowed(&self, caps: &Value, context: &Value, uid: &str, now: i64) -> Allowed {
        if !self.valid() || !can_inspect(caps) {
            return Allowed::default();
        }
        let Some(m) = context
            .as_array()
            .and_then(|list| list.iter().find(|v| n(v, "id") == self.id))
        else {
            return Allowed::default();
        };
        let time = n(m, "timestamp");
        let age = now.saturating_sub(time);
        if !is_own(m, uid)
            || s(m, "messageType") != "comment"
            || !s(m, "systemMessage").is_empty()
            || b(m, "deleted")
            || s(m, "message") != self.original
            || m.get("messageParameters").is_some_and(|p| {
                !(p.is_null()
                    || p.as_object().is_some_and(|o| o.is_empty())
                    || p.as_array().is_some_and(|a| a.is_empty()))
            })
            || time <= 0
            || age < 0
        {
            return Allowed::default();
        }
        Allowed {
            edit: age < 24 * 3600 && feature(caps, "edit-messages"),
            delete: age < 6 * 3600 && feature(caps, "delete-messages"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixtures() -> (Change, Value, Value) {
        (
            Change {
                room: "sala1".into(),
                id: 12,
                original: "texto".into(),
                action: Action::Inspect,
            },
            json!({"capabilities":{"spreed":{"features":["edit-messages","chat-get-context","delete-messages"]}}}),
            json!([{"id":12,"message":"texto","timestamp":123,"actorType":"users","actorId":"eu","messageType":"comment","messageParameters":{}}]),
        )
    }
    #[test]
    fn own_text_only_with_fresh_origin() {
        let (c, caps, context) = fixtures();
        let access = |source: &Value| c.allowed(&caps, source, "eu", 130);
        assert_eq!(
            access(&context),
            Allowed {
                edit: true,
                delete: true
            }
        );
        for (key, other) in [
            ("id", json!(13)),
            ("message", json!("alterada")),
            ("actorType", json!("guests")),
            ("actorId", json!("outra")),
            ("messageType", json!("comment_deleted")),
            ("systemMessage", json!("message_edited")),
            ("messageParameters", json!({"file":{}})),
            ("timestamp", json!(1300)),
        ] {
            let mut other_context = context.clone();
            other_context[0][key] = other;
            assert_eq!(access(&other_context), Allowed::default(), "{key}");
        }
    }
    #[test]
    fn check_server_and_time_limits() {
        let (c, mut caps, context) = fixtures();
        assert!(!c.allowed(&caps, &context, "eu", 123 + 6 * 3600).delete);
        assert!(c.allowed(&caps, &context, "eu", 123 + 6 * 3600).edit);
        assert_eq!(
            c.allowed(&caps, &context, "eu", 123 + 24 * 3600),
            Allowed::default()
        );
        caps["capabilities"]["spreed"]["features"] = json!(["chat-get-context", "delete-messages"]);
        assert_eq!(
            c.allowed(&caps, &context, "eu", 140),
            Allowed {
                edit: false,
                delete: true
            }
        );
        caps["capabilities"]["spreed"]["features"] = json!(["edit-messages"]);
        assert!(!can_inspect(&caps));
        assert_eq!(c.allowed(&caps, &context, "eu", 140), Allowed::default());
    }
}
