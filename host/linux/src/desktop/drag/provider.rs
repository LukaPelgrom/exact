//! Public representations never own a private item or a session.
mod document;
mod files;

use document::Document;
use exact_core_engine::drag::PublicOffer;
use exact_linux_api::photos::Photos;
use files::Collection;
use gtk4::{gdk, gio, glib, prelude::*};
use std::sync::Arc;

fn decode(encoded: &str) -> Option<Vec<String>> {
    if !encoded.is_empty() && !encoded.ends_with('\n') || encoded.contains('\0') {
        return None;
    }
    let mut fields = Vec::new();
    for entry in encoded.split_terminator('\n') {
        if fields.len() >= 4096 {
            return None;
        }
        fields.push(glib::Uri::unescape_string(entry, None)?.to_string());
    }
    Some(fields)
}

pub(super) fn prepare(offer: PublicOffer<'_>, photos: &Photos) -> Option<gdk::ContentProvider> {
    let mut providers = Vec::new();
    match offer {
        PublicOffer::Card {
            text,
            html,
            pictures,
        } => {
            if !text.is_empty() {
                providers.push(gdk::ContentProvider::for_value(&text.to_value()));
            }
            if let Some(doc) = Document::read(html, pictures, photos) {
                providers.push(deferred(Public::Html(Arc::new(doc))));
            }
        }
        PublicOffer::Files { paths, names } => {
            let collection = Collection::read(paths, names, photos)?;
            providers.push(deferred(Public::Files(Arc::new(collection))));
        }
    }
    match providers.len() {
        0 => None,
        1 => providers.pop(),
        _ => Some(gdk::ContentProvider::new_union(&providers)),
    }
}

#[derive(Clone)]
enum Public {
    Html(Arc<Document>),
    Files(Arc<Collection>),
}

glib::wrapper! {
    pub struct Deferred(ObjectSubclass<imp::Deferred>) @extends gdk::ContentProvider;
}

fn deferred(public: Public) -> gdk::ContentProvider {
    use glib::subclass::prelude::*;
    let provider: Deferred = glib::Object::new();
    assert!(provider.imp().public.set(public).is_ok());
    provider.upcast()
}

fn error(message: &str) -> glib::Error {
    glib::Error::new(gio::IOErrorEnum::Failed, message)
}

mod imp {
    use super::*;
    use gdk::subclass::prelude::*;
    use std::{cell::OnceCell, future::Future, pin::Pin};

    #[derive(Default)]
    pub struct Deferred {
        pub(super) public: OnceCell<Public>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Deferred {
        const NAME: &'static str = "ExactLinkContent";
        type Type = super::Deferred;
        type ParentType = gdk::ContentProvider;
    }
    impl ObjectImpl for Deferred {}
    impl ContentProviderImpl for Deferred {
        fn formats(&self) -> gdk::ContentFormats {
            match self.public.get() {
                Some(Public::Html(_)) => gdk::ContentFormats::new(&["text/html"]),
                Some(Public::Files(_)) => {
                    // Advertising the GType itself would require synchronous
                    // materialization. Request only the platform serializers.
                    let formats = gdk::ContentFormats::for_type(gdk::FileList::static_type())
                        .union_serialize_mime_types();
                    let names = [
                        "application/vnd.portal.filetransfer",
                        "application/vnd.portal.files",
                        "text/uri-list",
                    ];
                    gdk::ContentFormats::new(
                        &names
                            .into_iter()
                            .filter(|m| formats.contain_mime_type(m))
                            .collect::<Vec<_>>(),
                    )
                }
                None => gdk::ContentFormats::new(&[]),
            }
        }

        fn write_mime_type_future(
            &self,
            mime: &str,
            stream: &gio::OutputStream,
            priority: glib::Priority,
        ) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let stream = stream.clone();
            let mime = mime.to_owned();
            let public = self
                .public
                .get()
                .filter(|_| self.formats().contain_mime_type(&mime))
                .cloned();
            Box::pin(async move {
                let public = public.ok_or_else(|| error("unknown link representation"))?;
                match public {
                    Public::Html(doc) => {
                        let bytes = gio::spawn_blocking(move || doc.bytes())
                            .await
                            .map_err(|_| error("HTML transfer interrupted"))?;
                        let (_, _, err) = stream
                            .write_all_future(bytes, priority)
                            .await
                            .map_err(|(_, e)| e)?;
                        if let Some(e) = err {
                            return Err(e);
                        }
                        Ok(())
                    }
                    Public::Files(collection) => {
                        let files = collection.clone();
                        let paths = gio::spawn_blocking(move || files.paths())
                            .await
                            .map_err(|_| error("file transfer interrupted"))?
                            .map_err(|e| error(&e))?;
                        let files: Vec<_> = paths.into_iter().map(gio::File::for_path).collect();
                        let value = gdk::FileList::from_array(&files).to_value();
                        gdk::content_serialize_future(&stream, &mime, &value, priority).await
                    }
                }
            })
        }
    }
}

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
