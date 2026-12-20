//! A hostless test can observe collection publication attempts in either build profile.
use super::*;
use std::cell::Cell;

/// Open a collection with an app module and report publication attempts on clean close.
/// Ordinary startup uses the writer directly.
pub fn start_observed_module_collection<O>(
    dir: &Path,
    app: &Path,
    hosts: Hosts,
    carriers: AppCarriers,
    count: O,
) -> Result<crate::Started, String>
where
    O: FnOnce(Result<usize, String>) + Send + 'static,
{
    begin_prepared(Some(app), dir, hosts, move |app| {
        let app = app.expect("app session");
        let prepared = PreparedCollection::compile(app, None)?;
        if !prepared.has_app_sources() {
            return Err("the check needs an app source".into());
        }
        if carriers.module.is_none() {
            return Err("Register an app.ts module carrier.".into());
        }
        let app = app.to_owned();
        Ok(move |begun: Begun, ready| {
            let live = collection(&begun, &app, prepared, carriers, |writer| Observed {
                writer,
                count: Cell::new(Some(count)),
            });
            begun.started(ready, live);
        })
    })
}

struct Observed<O> {
    writer: Worker<CollectionCapability>,
    count: Cell<Option<O>>,
}

impl<O: FnOnce(Result<usize, String>)> Door for Observed<O> {
    fn post(
        &self,
        work: Posted<CollectionCapability>,
    ) -> Result<(), Box<NotPosted<CollectionCapability>>> {
        Door::post(&self.writer, work)
    }

    fn pumped(&self) {
        Door::pumped(&self.writer);
    }

    fn close(&self) -> Result<usize, exact_partition_writer::Refused> {
        Door::close(&self.writer)
    }

    fn observe_end(&self, read: impl FnOnce() -> Result<usize, String>) {
        if let Some(count) = self.count.take() {
            count(read());
        }
    }
}
