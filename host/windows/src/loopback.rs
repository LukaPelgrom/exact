//! The packaged loopback GET and JSON POST, and the check of the plan that declares them.
use crate::{require_grant, Answer, Calls, Sources};
use exact_plan::Plan;

pub struct LocalGet {
    pub url: String,
    pub manifest: String,
}

impl Calls for LocalGet {
    fn call(&mut self, source: &str, args: &[exact_plan::Value], answer: Answer) {
        ().call(source, args, answer);
    }
}

impl Sources for LocalGet {
    const NAMES: &'static [&'static str] = &[];
    fn local_get(&self) -> Option<&LocalGet> {
        Some(self)
    }
}

/// A permanent editor, a catalogue GET and a separate JSON submission on the same origin.
#[cfg(feature = "local-form")]
pub struct LocalForm {
    pub read: LocalGet,
    pub post: String,
}

#[cfg(feature = "local-form")]
impl Calls for LocalForm {
    fn call(&mut self, source: &str, args: &[exact_plan::Value], answer: Answer) {
        ().call(source, args, answer);
    }
}

#[cfg(feature = "local-form")]
impl Sources for LocalForm {
    const NAMES: &'static [&'static str] = &[];
    const SINGLE_INPUT: bool = true;
    #[cfg(feature = "text-export")]
    const TEXT_EXPORT: bool = true;
    #[cfg(any(feature = "copy-text", feature = "global-shortcuts"))]
    fn output_manifest(&self) -> Option<&str> {
        Some(&self.read.manifest)
    }
    fn local_get(&self) -> Option<&LocalGet> {
        Some(&self.read)
    }
    fn local_post(&self) -> Option<&str> {
        Some(&self.post)
    }
}

impl LocalGet {
    pub(crate) fn admit(&self, plan: &Plan, mut post: Option<&str>) -> Result<(), String> {
        let origin = display::Loopback::origin(&self.url)?;
        let mut get = Some(self.url.as_str());
        for row in plan.fetches.iter() {
            let source = plan
                .sources
                .get(row.source.0 as usize)
                .ok_or("missing loopback source")?;
            let url = plan.str(row.url);
            let valid = match plan.str(row.method) {
                "GET" => {
                    get.take() == Some(url)
                        && plan.str(row.body).is_empty()
                        && row.params.is_empty()
                }
                "POST" if cfg!(feature = "local-form") => {
                    post.take() == Some(url)
                        && url != self.url
                        && display::Loopback::origin(url)? == origin
                        && plan.str(row.body) == "json"
                        && !row.params.is_empty()
                }
                _ => false,
            };
            if !valid
                || plan.str(row.origin) == Plan::SERVING_ORIGIN
                || !row.headers.is_empty()
                || plan.resources.iter().any(|r| r.source == source.name)
            {
                return Err("use a fixed loopback GET or JSON POST from a button action".into());
            }
        }
        if get.is_some() || post.is_some() {
            return Err("declare each packaged loopback operation once".into());
        }
        let manifest: serde_json::Value =
            serde_json::from_str(&self.manifest).map_err(|e| format!("app.json: {e}"))?;
        if manifest.get("event_streams").is_some() {
            return Err("event_streams requires the web publisher".into());
        }
        if manifest.get("ndjson_posts").is_some() && !cfg!(feature = "local-stream") {
            return Err("enable local-stream for ndjson_posts".into());
        }
        require_grant(&manifest, &format!("net.fetch {origin}"))
    }
}
