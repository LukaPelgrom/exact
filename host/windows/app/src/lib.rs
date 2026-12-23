//! Load the package beside this program, check it and run it (LLP 1271.000).
#[cfg(feature = "standard")]
pub mod saved;
#[cfg(windows)]
mod window;

use exact_plan::{Plan, Value};
use exact_windows::{Answer, Calls, Program, Sources};
#[cfg(feature = "standard")]
use exact_windows_api::writes;
use exact_windows_api::{App, Runner};
use std::{ffi::OsString, path::PathBuf};

pub const PACKAGE: &str = "app.exact";

/// What the command line asks of a packaged app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Protocol,
    /// Check the package without opening a window.
    Verify,
    /// Report the first frame to the parent, and close when it does.
    Dev,
    Open,
}

/// `--verify` and `--dev` can name a package. Windows can hold a new copy of an
/// unsigned program for a virus scan, so `exact dev` runs the installed one.
pub type Asked = (Request, Option<PathBuf>);

pub fn request(mut args: impl Iterator<Item = OsString>) -> Result<Asked, String> {
    let (first, package) = (args.next(), args.next().map(PathBuf::from));
    let request = match first.as_ref().map(|a| a.to_string_lossy()).as_deref() {
        None => Request::Open,
        Some("--protocol") => Request::Protocol,
        Some("--verify") => Request::Verify,
        Some("--dev") => Request::Dev,
        Some(other) => {
            return Err(format!(
                "unknown argument {other:?}. Use --protocol, --verify or --dev."
            ))
        }
    };
    let extra = package.is_some() && !matches!(request, Request::Verify | Request::Dev);
    if extra || args.next().is_some() {
        return Err("too many arguments".into());
    }
    Ok((request, package))
}

/// What the standard program gives a page: its pictures, its requests and what
/// it keeps on this computer.
#[derive(Default)]
pub struct Standard {
    #[cfg(feature = "standard")]
    artwork: Option<std::sync::Arc<exact_windows::Artwork>>,
    #[cfg(feature = "standard")]
    app: Option<App>,
    /// The part of app.json that the window library reads.
    #[cfg(feature = "standard")]
    manifest: String,
    #[cfg(feature = "standard")]
    kept: Option<Kept>,
    /// How to ask the system for the date, zone and locale.
    #[cfg(feature = "standard")]
    pub place: Option<exact_windows::place::Read>,
    #[cfg(feature = "script")]
    script: Option<exact_windows::Script>,
}

#[cfg(feature = "standard")]
struct Kept {
    settings: std::sync::Arc<saved::Settings>,
    folder: std::sync::Arc<saved::Folder>,
    notify: Notify,
}

/// Tells the person something, and returns when they have read it.
pub type Notify = fn(&str);

#[cfg(feature = "standard")]
impl Standard {
    /// Keep the app's values, rows and unfinished writes in `folder`.
    pub fn keep(&mut self, folder: saved::Folder, notify: Notify) -> Result<(), String> {
        let failed = move |e: String| notify(&format!("A setting could not be saved. {e}"));
        let settings = std::sync::Arc::new(saved::Settings::open(&folder, failed)?);
        self.kept = Some(Kept {
            settings,
            folder: folder.into(),
            notify,
        });
        Ok(())
    }
}

impl Calls for Standard {
    fn call(&mut self, source: &str, args: &[Value], answer: Answer) {
        #[cfg(feature = "script")]
        if let Some(script) = &mut self.script {
            return script.call(source, args, answer);
        }
        ().call(source, args, answer);
    }

    #[cfg(feature = "standard")]
    fn settings(&self) -> Option<std::sync::Arc<dyn exact_core_plan::RootSettings>> {
        Some(self.kept.as_ref()?.settings.clone())
    }

    #[cfg(feature = "standard")]
    fn place(&mut self) -> Option<exact_windows::place::Read> {
        self.place.take()
    }
}

impl Sources for Standard {
    const NAMES: &'static [&'static str] = &[];
    const DATA: bool = true;

    #[cfg(feature = "script")]
    fn answers(&self, _: &str) -> bool {
        // Loading compared the page's functions with the bytecode's exports.
        self.script.is_some()
    }

    #[cfg(feature = "standard")]
    const FORMS: bool = true;
    #[cfg(feature = "standard")]
    const OUTSIDE: bool = true;
    #[cfg(feature = "standard")]
    const TEXT_EXPORT: bool = true;

    #[cfg(feature = "standard")]
    fn output_manifest(&self) -> Option<&str> {
        Some(&self.manifest)
    }

    #[cfg(feature = "standard")]
    fn artwork(&self) -> Option<&std::sync::Arc<exact_windows::Artwork>> {
        self.artwork.as_ref()
    }

    /// The package's admission checked each request.
    #[cfg(feature = "standard")]
    fn answers_http(&self, _: &Plan) -> bool {
        self.app.is_some()
    }

    #[cfg(feature = "standard")]
    fn http(
        &self,
        plan: &Plan,
        wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<Box<dyn exact_windows::Http>>, String> {
        let local = self.app.as_ref().and_then(|app| app.local.clone());
        if local.is_none() && !writes(plan) {
            return Ok(None);
        }
        let kept = self.kept.as_ref().ok_or("the app has no folder")?;
        if let Some(local) = local {
            let rows = Box::new(kept.folder.entry("rows"));
            return Ok(Some(Box::new(exact_windows::Local::over(rows, local)?)));
        }
        let service = exact_windows::Service::over(Box::new(kept.folder.entry("write")), plan)?;
        let (notify, answered) = (kept.notify, wake.clone());
        let notice = move |notice: exact_windows::Notice| {
            let answered = answered.clone();
            std::thread::spawn(move || {
                notify(&notice.detail);
                let _ = notice.acknowledge.send(());
                answered();
            });
        };
        let window = service.window(1, notice, Default::default(), move || wake())?;
        Ok(Some(Box::new(window)))
    }
}

/// Apply the package's admission, then the window library's own.
pub fn check(bytes: &[u8], runner: Runner) -> Result<(App, Plan, Standard), String> {
    let (app, plan, _art) = exact_windows_api::decode(bytes, runner)?;
    let page = Standard {
        #[cfg(feature = "standard")]
        artwork: match exact_windows::Artwork::needed(&plan) {
            true => Some(
                exact_windows::Artwork::read(_art.pictures, &_art.symbols, &_art.vectors)?.into(),
            ),
            false => None,
        },
        #[cfg(feature = "standard")]
        manifest: serde_json::json!({ "grants": app.grants }).to_string(),
        #[cfg(feature = "standard")]
        app: Some(app.clone()),
        #[cfg(feature = "standard")]
        kept: None,
        #[cfg(feature = "standard")]
        place: None,
        #[cfg(feature = "script")]
        script: match runner {
            Runner::Script => {
                let script = exact_windows::Script::verified(&plan, app.module.clone(), &[])?;
                Some(script)
            }
            _ => None,
        },
    };
    match runner {
        Runner::Plain => Program::admit(plan.clone(), &app.start)?,
        Runner::Standard | Runner::Script => Program::admit_with(plan.clone(), &app.start, &page)?,
    };
    Ok((app, plan, page))
}

/// The program's entry. On another system it can only explain itself.
pub fn main(runner: Runner) {
    #[cfg(windows)]
    window::main(runner);
    #[cfg(not(windows))]
    {
        eprintln!("run {} on Windows", runner.program());
        std::process::exit(1);
    }
}
