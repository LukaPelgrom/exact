//! The game's two paged maps, each its own saved type.
//!
//! A `PagedMap` names one record whatever its key and value, so a world holding
//! two of different types is refused as a duplicate. Each map here is a type of
//! its own whose shape is the sequence of its entries, as a save writes them.

use exact_game_core::data::{DecodeError, Reader, SavedField, Shape, Writer};
use exact_game_core::{Data, PagedMap};

macro_rules! map {
    ($(#[$doc:meta])* $name:ident, $entry:ident ($key:ident: $k:ty, $value:ident: $v:ty), $id:literal) => {
        $(#[$doc])*
        #[derive(Clone, Default, PartialEq)]
        pub struct $name(pub PagedMap<$k, $v>);

        /// One entry, as a save writes it.
        #[derive(Clone, Copy, Debug, PartialEq, Data)]
        #[data(name = $id)]
        pub struct $entry {
            pub $key: $k,
            pub $value: $v,
        }

        impl Data for $name {
            fn encode(&self, w: &mut Writer) {
                self.0.encode(w);
            }
            fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
                PagedMap::decode(r).map($name)
            }
            fn shape() -> Shape {
                Vec::<$entry>::shape()
            }
        }

        impl SavedField for $name {
            const INLINE: bool = false;
        }

        impl std::ops::Deref for $name {
            type Target = PagedMap<$k, $v>;
            fn deref(&self) -> &Self::Target {
                &self.0
            }
        }

        impl std::ops::DerefMut for $name {
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.0
            }
        }
    };
}

map!(
    /// The schedule's events by when they are due.
    Queue,
    QueueEntry(due: crate::schedule::Due, event: crate::schedule::Event),
    "plant-life.queue-entry"
);
map!(
    /// The plant on each occupied plot, by the plot's key.
    Tiles,
    TileEntry(key: u32, plant: exact_game_core::Entity),
    "plant-life.tile-entry"
);
