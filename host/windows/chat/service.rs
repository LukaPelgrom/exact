use exact_plan::{Plan, Value};
use exact_windows::{Answer, Calls, LocalForm, LocalGet, Script, Sources};

pub struct Session {
    form: LocalForm,
    script: Script,
}

impl Session {
    pub fn new(plan: &Plan, form: LocalForm) -> Result<Self, String> {
        let module = include_bytes!(concat!(env!("OUT_DIR"), "/local-chat.ibc"));
        let script = Script::verified(plan, module.to_vec(), &[])?;
        Ok(Self { form, script })
    }
}

impl Sources for Session {
    const NAMES: &'static [&'static str] = &["transcript"];
    const SINGLE_INPUT: bool = true;
    const COMMAND_BUTTONS: bool = true;
    const TITLE_BAR: bool = true;
    const SCROLL_BUTTONS: bool = true;
    const TEXT_EXPORT: bool = true;
    const POST_ATTENTION: Option<(&'static str, &'static str)> = Some(("flash", "complete"));

    fn local_get(&self) -> Option<&LocalGet> {
        self.form.local_get()
    }

    fn local_post(&self) -> Option<&str> {
        self.form.local_post()
    }

    fn output_manifest(&self) -> Option<&str> {
        self.form.output_manifest()
    }
}

impl Calls for Session {
    fn call(&mut self, name: &str, args: &[Value], answer: Answer) {
        self.script.call(name, args, answer);
    }
}
