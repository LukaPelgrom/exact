//! What a game gives the window's host to start a world: its identity, its args,
//! its seed and the producers that draw it.
use crate::{held, Consumer, DirectoryStore, Reader, Seed, Wake, World};
use exact_game_asset::Shelf;
use exact_game_core::{Game, Identity};
use exact_game_durable::Store;
use exact_game_render_core::Renderer;
use exact_game_session::{NativeProducers, Origin, Refusal, Session};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) const SAVE: &str = "whole-save";

pub(crate) struct Restored {
    pub store: Option<DirectoryStore>,
    pub bindings: Option<exact_game_session::Bindings>,
    pub refusal: Option<String>,
}

/// Where a consumer is made: a window's live loop, or a held run, which opens no
/// device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    Live,
    Held,
}

/// What adds the producers that draw pictures from a shelf.
type Add = fn(&mut Renderer, &Shelf);

type AttachConsumer = dyn Fn(&mut World, Run, Option<Wake>) -> Result<(), String> + Send + Sync;

/// A world of game `G` to start: the game's identity, its args, its seed and the
/// producers that draw it.
pub struct Start<G: Game> {
    identity: Identity,
    args: G::Args,
    seed: u64,
    producers: NativeProducers,
    consumer: Option<Arc<AttachConsumer>>,
    surface: Option<fn() -> Box<dyn crate::Surface>>,
    store: Option<Box<Path>>,
    stops_on_refused_save: bool,
    pictures: Option<(PathBuf, Add)>,
    shaders: Option<std::sync::Arc<[u8]>>,
    #[cfg(all(unix, any(test, feature = "save-on-signals")))]
    pub(crate) watch: Option<Arc<crate::signals::Watched>>,
}

impl<G: Game> Clone for Start<G> {
    fn clone(&self) -> Self {
        Start {
            identity: self.identity,
            args: self.args.clone(),
            seed: self.seed,
            producers: self.producers.clone(),
            consumer: self.consumer.clone(),
            surface: self.surface,
            store: self.store.clone(),
            stops_on_refused_save: self.stops_on_refused_save,
            pictures: self.pictures.clone(),
            shaders: self.shaders.clone(),
            #[cfg(all(unix, any(test, feature = "save-on-signals")))]
            watch: self.watch.clone(),
        }
    }
}

impl<G: Game> Start<G> {
    /// A world of `args` for the game of `identity`: the digests of its logic and
    /// its simulation content (LLP 1183.000 F7), which its saves carry and a load
    /// checks. Its seed is zero and it draws nothing until given producers.
    pub fn new(identity: Identity, args: G::Args) -> Self {
        Start {
            identity,
            args,
            seed: 0,
            producers: Arc::new(|_| {}),
            consumer: None,
            surface: None,
            store: None,
            stops_on_refused_save: false,
            pictures: None,
            shaders: None,
            #[cfg(all(unix, any(test, feature = "save-on-signals")))]
            watch: None,
        }
    }

    /// Draws pictures from files (LLP 1183.006): `baked` is the directory the bake
    /// wrote (`facts`, `catalogue`, `records/<digest>`), and `add` adds the
    /// producers that draw from the shelf, after those `producers` adds. The world
    /// starts from the facts, and shows nothing until every record of `start` has
    /// arrived.
    pub fn pictures(self, baked: impl Into<PathBuf>, add: fn(&mut Renderer, &Shelf)) -> Self {
        let pictures = Some((baked.into(), add));
        Start { pictures, ..self }
    }

    /// The game's shader bundle (LLP 1187 D3): its table from selection to key,
    /// then its executor's manifest. A device that compiles no source registers it;
    /// one that compiles source never reads it. A start given one has its sessions'
    /// renderers record their selections.
    pub fn shaders(self, bundle: impl Into<std::sync::Arc<[u8]>>) -> Self {
        let shaders = Some(bundle.into());
        Start { shaders, ..self }
    }

    pub(crate) fn bundle(&self) -> Option<&[u8]> {
        self.shaders.as_deref()
    }

    #[cfg(all(feature = "wgpu", any(target_os = "macos", target_os = "linux")))]
    pub(crate) fn shared_bundle(&self) -> Option<Arc<[u8]>> {
        self.shaders.clone()
    }

    pub fn seed(self, seed: u64) -> Self {
        Start { seed, ..self }
    }

    pub fn producers(self, producers: impl Fn(&mut Renderer) + Send + Sync + 'static) -> Self {
        Start {
            producers: Arc::new(producers),
            ..self
        }
    }

    /// Makes a consumer for the world's deliveries once per run, on the world's
    /// thread. Clones of this start share the closure and its captures. Use a
    /// fresh recorder for each recording. Without a consumer the world keeps
    /// no deliveries.
    pub fn consumer(self, make: impl Fn(Run, Reader) -> Consumer + Send + Sync + 'static) -> Self {
        // Only games that install a consumer link its setup and session guard.
        let attach = move |world: &mut World, run, wake: Option<Wake>| {
            let reader = world.reader();
            let mut consumer = world.session.read(|_| make(run, reader.clone()))?;
            if let Some(wake) = wake {
                consumer.wake_by(wake);
            }
            world.consume(reader, consumer);
            Ok(())
        };
        Start {
            consumer: Some(Arc::new(attach)),
            ..self
        }
    }

    /// Installs a surface-record producer for an overlay UI (e.g. Contract HUD).
    pub fn surface(self, make: fn() -> Box<dyn crate::Surface>) -> Self {
        let surface = Some(make);
        Start { surface, ..self }
    }

    /// Keeps a whole save and its player settings in one blob in `directory`.
    pub fn store(self, directory: impl Into<PathBuf>) -> Self {
        Start {
            store: Some(directory.into().into_boxed_path()),
            ..self
        }
    }

    /// Keeps data in the platform application-data directory for `application`.
    pub fn store_default(self, application: &str) -> Result<Self, String> {
        Ok(self.store(default_store(application)?))
    }

    /// Stops launch if this build cannot restore the save in [`Self::store`] or
    /// [`Self::store_default`]. The host reports the cause and leaves the world
    /// and settings in place, even when a held run requests `--load FILE`.
    /// By default the host discards a refused save and starts a new world.
    pub fn stop_on_refused_save(self) -> Self {
        Start {
            stops_on_refused_save: true,
            ..self
        }
    }

    pub(crate) fn keeps_saves(&self) -> bool {
        self.store.is_some()
    }

    pub fn args(&self) -> &G::Args {
        &self.args
    }

    pub(crate) fn parts(&self) -> (Identity, u64, &NativeProducers) {
        (self.identity, self.seed, &self.producers)
    }

    /// Both the store and `--save` keep a plain save. A game with pictures
    /// needs the session's facts to resolve the digests in that save.
    pub(crate) fn load_save(&self, session: &mut Session, save: &[u8]) -> Result<(), Refusal> {
        if self.pictures.is_some() {
            session.load(&session.with_content(save))
        } else {
            session.load(save)
        }
    }

    pub(crate) fn consumer_setup(&self) -> Option<&AttachConsumer> {
        self.consumer.as_deref()
    }

    pub(crate) fn surfaces(&self) -> Option<fn() -> Box<dyn crate::Surface>> {
        self.surface
    }

    /// A session holding the world; refuses a registration the core refuses, and
    /// with pictures, a file it cannot read or a record the session refuses.
    pub fn session(&self, seed: Option<Seed>) -> Result<Session, String> {
        let mut session = sized(seed);
        // A start given a shader bundle may run where the device compiles no source.
        if self.shaders.is_some() {
            session.record_shader_selections()?;
        }
        if let Some((baked, add)) = &self.pictures {
            crate::shelf::make::<G>(&mut session, self, baked, *add, seed)?;
            return Ok(session);
        }
        session.make(|| {
            Ok(Origin::native::<G>(
                self.identity,
                self.args.clone(),
                self.seed,
                self.producers.clone(),
            ))
        })?;
        Ok(session)
    }

    pub(crate) fn restore(
        &self,
        session: &mut Session,
        defaults: Option<exact_game_session::Bindings>,
    ) -> Result<Restored, String> {
        let Some(directory) = &self.store else {
            return Ok(Restored {
                store: None,
                bindings: defaults,
                refusal: None,
            });
        };
        let mut store = DirectoryStore::open(directory).map_err(|e| e.to_string())?;
        let (bindings, refusal) = match store.get(SAVE).map_err(|e| e.to_string())? {
            Some(blob) => match (|| {
                let (save, settings) = held::kept_parts(&blob).map_err(|error| {
                    if self.stops_on_refused_save {
                        format!("E0743: {error}")
                    } else {
                        format!("E0743: stored data is malformed ({error}); fix: reset it and keep a new save")
                    }
                })?;
                let mut settings = exact_game_session::PlayerSettings::decode(settings)?;
                if !save.is_empty() {
                    self.load_save(session, save)?;
                }
                // The next settings write commits the merged table.
                let conflicts = defaults
                    .as_ref()
                    .map(|stated| settings.add_stated(stated))
                    .unwrap_or_default();
                let bindings = settings.bindings().cloned();
                session.restore_settings(settings)?;
                for line in conflicts {
                    eprintln!("{line}");
                }
                Ok::<_, String>(bindings)
            })() {
                Ok(bindings) => (bindings, None),
                Err(reason) if self.stops_on_refused_save => {
                    let cause = reason
                        .rsplit_once("; fix: ")
                        .map_or(reason.as_str(), |(why, _)| why);
                    return Err(format!(
                        "{cause}; the stored save is kept; fix: open it with a build that reads it, or \
                         start without Start::stop_on_refused_save to discard it with its settings"
                    ));
                }
                Err(reason) => {
                    store.drop(SAVE).map_err(|e| e.to_string())?;
                    *session = self.session(None)?;
                    (defaults, Some(reason))
                }
            },
            None => (defaults, None),
        };
        Ok(Restored {
            store: Some(store),
            bindings,
            refusal,
        })
    }
}

/// The default application-data directory: `Library/Application Support/<application>`
/// under the home directory on macOS, and `$XDG_DATA_HOME/<application>` or
/// `.local/share/<application>` under the home directory on Linux.
pub fn default_store(application: &str) -> Result<PathBuf, String> {
    exact_game_durable::valid_name(application).map_err(|e| e.to_string())?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    #[cfg(target_os = "macos")]
    let base = absolute("HOME").map(|home| home.join("Library/Application Support"));
    #[cfg(target_os = "linux")]
    let base = absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/share")));
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let base: Option<PathBuf> = None;
    base.map(|path| path.join(application)).ok_or_else(|| {
        "application data directory unavailable; fix: call Start::store with a directory".into()
    })
}

/// A session with no world, which knows sizes as a seeded session does.
pub(crate) fn sized(seed: Option<Seed>) -> Session {
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut session = Session::new(1, 0);
    #[cfg(debug_assertions)]
    {
        session.seed = seed.and_then(Seed::shared);
    }
    let _ = seed;
    session
}

#[cfg(test)]
mod tests;
