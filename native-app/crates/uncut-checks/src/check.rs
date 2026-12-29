use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_model::{Frame, Id, JsonField, Object, Op};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Warn,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Warn => "warn",
            Self::Info => "info",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "warn" => Some(Self::Warn),
            "info" => Some(Self::Info),
            _ => None,
        }
    }
}

/// Ops for one edit, and what the history calls it.
#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    pub summary: String,
    pub ops: Vec<Op>,
}

impl Fix {
    pub fn new(summary: impl Into<String>, ops: Vec<Op>) -> Self {
        Self {
            summary: summary.into(),
            ops,
        }
    }

    pub fn to_value(&self) -> Value {
        let ops: Vec<_> = self.ops.iter().map(Op::to_value).collect();
        json!({ "summary": self.summary, "ops": ops })
    }
}

/// [start, end) in frames of the project.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSpan {
    pub start: Frame,
    pub end: Frame,
}

/// What a rule found, before the rule's name and severity are put on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// The rule's id plus what it's about: unique among the findings of a project.
    pub key: String,
    /// One plain sentence.
    pub message: String,
    /// When it isn't the rule's own.
    pub severity: Option<Severity>,
    pub items: Option<Vec<Id>>,
    /// Where to look.
    pub frame: Option<Frame>,
    pub span: Option<FrameSpan>,
    pub fix: Option<Fix>,
    /// What to do by hand.
    pub hint: Option<String>,
}

impl Finding {
    pub fn new(key: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            message: message.into(),
            severity: None,
            items: None,
            frame: None,
            span: None,
            fix: None,
            hint: None,
        }
    }

    pub fn item(self, id: &str) -> Self {
        self.items(vec![id.to_owned()])
    }

    pub fn items(mut self, ids: Vec<Id>) -> Self {
        self.items = Some(ids);
        self
    }

    pub fn at(mut self, frame: Frame) -> Self {
        self.frame = Some(frame);
        self
    }

    pub fn over(mut self, start: Frame, end: Frame) -> Self {
        self.span = Some(FrameSpan { start, end });
        self
    }

    pub fn info(mut self) -> Self {
        self.severity = Some(Severity::Info);
        self
    }

    pub fn fix(mut self, fix: Option<Fix>) -> Self {
        self.fix = fix;
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The hint is for when there is no fix.
    pub fn fix_or_hint(self, fix: Option<Fix>, hint: &str) -> Self {
        if fix.is_some() {
            self.fix(fix)
        } else {
            self.hint(hint)
        }
    }
}

/// A finding of a rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub rule: String,
    pub severity: Severity,
    pub finding: Finding,
}

impl Check {
    /// The object the TypeScript app calls a `Check`. What isn't there is left out.
    pub fn to_value(&self) -> Value {
        let finding = &self.finding;
        let mut object = Object::new();
        let mut set = |key: &str, value: Option<Value>| {
            if let Some(value) = value {
                object.insert(key.to_owned(), value);
            }
        };
        set("id", Some(self.rule.as_str().into()));
        set("key", Some(finding.key.as_str().into()));
        set("severity", Some(self.severity.as_str().into()));
        set("message", Some(finding.message.as_str().into()));
        set("itemIds", finding.items.as_ref().map(JsonField::to_value));
        set("frame", finding.frame.map(number));
        let span = finding.span.map(|span| {
            let (start, end) = (number(span.start), number(span.end));
            json!({ "start": start, "end": end })
        });
        set("range", span);
        set("fix", finding.fix.as_ref().map(Fix::to_value));
        set("hint", finding.hint.as_deref().map(Value::from));
        Value::Object(object)
    }
}
