//! A first-party page and its explicitly selected siblings (LLP 1231.000 D30).
use super::*;
use exact_linux_api::page::Page as Assets;
use std::path::Path;

pub(super) struct Bundle(pub(super) Assets);

impl Documents {
    pub fn bundled(plan: &exact_plan::Plan, root: &Path, names: &[&str]) -> Result<Self, String> {
        Self::admitted(Assets::read(plan, root, names)?)
    }

    pub(in crate::desktop) fn admitted(
        (sites, page): (Vec<usize>, Assets),
    ) -> Result<Self, String> {
        let page = Page::Bundle(Arc::new(Bundle(page)));
        Self::checked(sites.into_iter().map(|site| (site, page.clone())).collect())
    }
}

const POLICY: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-src 'none'; base-uri 'none'; form-action 'none'; object-src 'none'; worker-src 'none'";
const SCHEME: &str = "exactpage";

impl Bundle {
    pub(super) async fn open(self: Arc<Self>, owner: &Weak<Load>) -> Option<()> {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).ok()?;
        let host = u128::from_be_bytes(random);
        let origin = format!("{SCHEME}://v{host:032x}");
        let url = format!("{origin}{}", self.0.entry);
        let context = web::WebContext::new();
        let security = context.security_manager()?;
        security.register_uri_scheme_as_secure(SCHEME);
        security.register_uri_scheme_as_cors_enabled(SCHEME);
        let prefix = origin.clone();
        context.register_uri_scheme(SCHEME, move |request| self.serve(&prefix, request));

        let rules = format!(
            r#"[{{"trigger":{{"url-filter":".*"}},"action":{{"type":"block"}}}},{{"trigger":{{"url-filter":"^{origin}/"}},"action":{{"type":"ignore-previous-rules"}}}}]"#
        );
        let view = prepare(
            owner,
            glib::Bytes::from_owned(rules.into_bytes()),
            POLICY,
            Some(&context),
        )
        .await?;
        listen(&view.user_content_manager()?, owner.clone(), &origin)?;
        navigation(&view, owner.clone(), url.clone());
        let current = owner.clone();
        view.connect_close(move |_| refuse(&current));
        view.load_uri(&url);
        Some(())
    }

    fn serve(&self, origin: &str, request: &web::URISchemeRequest) {
        use web::{gio, soup};
        let file = request
            .uri()
            .as_deref()
            .filter(|_| request.http_method().as_deref() == Some("GET"))
            .and_then(|url| url.strip_prefix(origin))
            .and_then(|path| self.0.get(path));
        let Some((body, mime)) = file else {
            request.finish_error(&mut glib::Error::new(
                gio::IOErrorEnum::NotFound,
                "Unknown page asset",
            ));
            return;
        };
        let data = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(body));
        let response = web::URISchemeResponse::new(&data, body.len() as i64);
        let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
        // Strict stylesheet loading checks the HTTP header as well as the response type.
        headers.append("Content-Type", mime);
        headers.append("Cache-Control", "no-store");
        headers.append("X-Content-Type-Options", "nosniff");
        if mime == "text/html" {
            headers.append(
                "Content-Security-Policy",
                &format!("sandbox allow-scripts allow-same-origin; {POLICY}"),
            );
        }
        response.set_http_headers(headers);
        response.set_content_type(mime);
        response.set_status(200, Some("OK"));
        request.finish_with_response(&response);
    }
}

const LISTENER: &str = r#"
(() => {
    if (!isSecureContext || location.origin !== 'ORIGIN') return;
    const channel = window.webkit.messageHandlers.page;
    const encoder = new TextEncoder();
    let start = performance.now(), count = 0;
    addEventListener('message', event => {
        if (!event.isTrusted || event.source !== window || event.origin !== 'ORIGIN'
            || typeof event.data !== 'string' || event.data.length > 4096
            || encoder.encode(event.data).length > 4096) return;
        const now = performance.now();
        if (now - start >= 1000) { start = now; count = 0; }
        if (++count <= 64) channel.postMessage(event.data);
    });
})();
"#;

fn listen(manager: &web::UserContentManager, owner: Weak<Load>, origin: &str) -> Option<()> {
    // Only GTK allocates slots. Dropping a queued action on any worker path
    // returns its slot, including discarded actions from a previous visit.
    let slots = Arc::new(());
    manager.connect_script_message_received(Some("page"), move |_, value| {
        let Some(load) = owner.upgrade().filter(|load| !load.failed.get()) else {
            return;
        };
        if !value.is_string() || Arc::strong_count(&slots) > 64 {
            return;
        }
        let Some(bytes) = value.to_string_as_bytes().filter(|s| s.len() <= 4096) else {
            return;
        };
        if let Ok(text) = std::str::from_utf8(&bytes) {
            let _ = load.tx.send(Action::Message(Box::new(Message {
                grant: load.grant.clone(),
                active: Arc::downgrade(&load.delivered.borrow()),
                text: text.into(),
                _slot: slots.clone(),
            })));
        }
    });
    let world = "exact.page";
    manager
        .register_script_message_handler("page", Some(world))
        .then_some(())?;
    manager.add_script(&web::UserScript::for_world(
        &LISTENER.replace("ORIGIN", origin),
        web::UserContentInjectedFrames::TopFrame,
        web::UserScriptInjectionTime::Start,
        world,
        &[],
        &[],
    ));
    Some(())
}

pub(in crate::desktop) struct Message {
    grant: Grant,
    active: std::sync::Weak<AtomicBool>,
    text: String,
    _slot: Arc<()>,
}

impl Message {
    pub(in crate::desktop) fn current(&self, surface: &Surface<'_>, visit: u64) -> bool {
        self.grant.current(surface, visit)
    }

    pub(in crate::desktop) fn apply(self, engine: &mut CoreEngine) -> Result<(), String> {
        let Some(_mount) = self.active.upgrade() else {
            return Ok(());
        };
        let g = self.grant;
        engine.webview_message(g.session, g.target, g.resource, &g.source, &self.text)
    }
}

#[cfg(test)]
#[path = "bundle_tests.rs"]
mod tests;
