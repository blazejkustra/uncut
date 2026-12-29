use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Goes up when a frame changes its shape or its meaning.
pub const PROTOCOL: u32 = 1;

/// Events a stream may send before its receiver grants more with `ClientFrame::Credit`.
pub const FIRST_CREDIT: u32 = 16;

/// The first frame of a client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    pub app: String,
}

/// The first frame of a server. With `error` the connection ends after it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub protocol: u32,
    pub app: String,
    /// The methods this server has. Every other one is refused as not available.
    pub methods: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub payload: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ClientFrame {
    Request(Request),
    /// The stream may send this many more events.
    Credit {
        id: u64,
        credit: u32,
    },
    /// Ends a stream. A call isn't taken back.
    Cancel {
        id: u64,
        cancel: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Response {
    Ok { id: u64, ok: Value },
    Error { id: u64, error: Value },
    Event { id: u64, event: Value },
    End { id: u64, end: Value },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn assert_wire<T>(frame: T, wire: Value)
    where
        T: std::fmt::Debug + PartialEq + Serialize + serde::de::DeserializeOwned,
    {
        assert_eq!(serde_json::to_value(&frame).unwrap(), wire);
        assert_eq!(serde_json::from_value::<T>(wire).unwrap(), frame);
    }

    #[test]
    fn frames_have_the_documented_shape() {
        assert_wire(
            Hello {
                protocol: 1,
                app: "0.1.0".to_string(),
            },
            json!({ "protocol": 1, "app": "0.1.0" }),
        );
        assert_wire(
            Request {
                id: 7,
                method: "project.open".to_string(),
                payload: json!({ "path": "/a" }),
            },
            json!({ "id": 7, "method": "project.open", "payload": { "path": "/a" } }),
        );
        assert_wire(
            Response::Ok {
                id: 7,
                ok: Value::Null,
            },
            json!({ "id": 7, "ok": null }),
        );
        assert_wire(
            Response::Error {
                id: 7,
                error: json!("NotFound"),
            },
            json!({ "id": 7, "error": "NotFound" }),
        );
        assert_wire(
            Response::Event {
                id: 7,
                event: json!([1]),
            },
            json!({ "id": 7, "event": [1] }),
        );
        assert_wire(
            Response::End {
                id: 7,
                end: Value::Null,
            },
            json!({ "id": 7, "end": null }),
        );
    }

    #[test]
    fn a_client_grants_credit_and_ends_streams() {
        let credit = ClientFrame::Credit { id: 7, credit: 4 };
        assert_wire(credit, json!({ "id": 7, "credit": 4 }));
        let cancel = ClientFrame::Cancel {
            id: 7,
            cancel: true,
        };
        assert_wire(cancel, json!({ "id": 7, "cancel": true }));
        let request = Request {
            id: 7,
            method: "project.get".to_string(),
            payload: Value::Null,
        };
        let read = serde_json::from_value(json!({ "id": 7, "method": "project.get" }));
        assert_eq!(read.ok(), Some(ClientFrame::Request(request)));
    }

    #[test]
    fn a_response_without_a_known_field_is_refused() {
        assert!(serde_json::from_value::<Response>(json!({ "id": 7 })).is_err());
    }
}
