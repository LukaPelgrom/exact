use display::Picture;
use exact_plan::Value;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Pending {
    preview: Option<(String, Picture)>,
    owner: Option<u64>,
    thumbnails: Vec<(String, Picture)>,
}

/// A window's serial worker publishes one preview and a separate group of
/// thumbnails. Only a resource reply can mount their keys in the painter.
#[derive(Clone, Default)]
pub struct PicturePreview(Arc<Mutex<Pending>>);

impl PicturePreview {
    /// The Contract record shared by file and embedded image resources.
    pub fn record(&self, bytes: &[u8]) -> Result<Value, String> {
        let (key, width, height) = self.publish(bytes)?;
        Ok(Value::record(vec![
            key.into(),
            Value::Number(width as f64),
            Value::Number(height as f64),
        ]))
    }

    #[cfg(feature = "embedded-pictures")]
    pub fn embedded(&self, encoded: &str) -> Result<Value, String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        if encoded.len() > 1 << 20 {
            return Err("Encoded image exceeds 1 MiB".into());
        }
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|_| "Invalid base64 image")?;
        self.record(&bytes)
    }

    /// Decode authorized bytes on a serial worker. Return the opaque image
    /// source and the oriented dimensions before scaling.
    pub fn publish(&self, bytes: &[u8]) -> Result<(String, u32, u32), String> {
        let (picture, width, height) = Self::decode(bytes, 1024)?;
        let key = Self::key()?;
        self.0.lock().unwrap().preview = Some((key.clone(), picture));
        Ok((key, width, height))
    }

    fn key() -> Result<String, String> {
        Ok(format!(
            "{:016x}",
            getrandom::u64().map_err(|e| e.to_string())?
        ))
    }

    fn decode(bytes: &[u8], limit: u32) -> Result<(Picture, u32, u32), String> {
        let exact_linux_api::Raster {
            width,
            height,
            rgba,
        } = exact_linux_api::raster(bytes)?;
        let image = image::RgbaImage::from_raw(width, height, rgba).ok_or("Invalid raster")?;
        let edge = width.max(height);
        let image = if edge > limit {
            let fit = |n: u32| ((n * limit + edge / 2) / edge).max(1);
            image::imageops::thumbnail(&image, fit(width), fit(height))
        } else {
            image
        };
        let picture = Picture {
            width: image.width(),
            height: image.height(),
            pixels: image.pixels().map(|p| u32::from_be_bytes(p.0)).collect(),
        };
        Ok((picture, width, height))
    }

    /// Replace the window's pending thumbnails before queueing a call.
    pub fn begin_thumbnails(&self, key: u64) {
        let mut pending = self.0.lock().unwrap();
        pending.owner = Some(key);
        pending.thumbnails.clear();
    }

    /// Pass the retired call key, or None when closing the window.
    pub fn cancel_thumbnails(&self, key: Option<u64>) {
        let mut pending = self.0.lock().unwrap();
        if key.is_none() || key == pending.owner {
            pending.owner = None;
            pending.thumbnails.clear();
        }
    }

    /// Read authorized bytes on the serial worker. A failed picture keeps
    /// its position as an empty source. Cancellation stops the next read.
    pub fn thumbnails(
        &self,
        key: u64,
        ids: &[String],
        mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Value, String> {
        if !(1..=4).contains(&ids.len())
            || ids.iter().enumerate().any(|(i, id)| ids[..i].contains(id))
        {
            return Err("Choose one to four distinct pictures.".into());
        }
        let current = || {
            let pending = self.0.lock().unwrap();
            (pending.owner == Some(key))
                .then_some(pending)
                .ok_or("Retired thumbnails")
        };
        let mut sources = Vec::new();
        let mut pictures = Vec::new();
        for id in ids {
            drop(current()?);
            let source = match read(id).and_then(|bytes| Self::decode(&bytes, 192)) {
                Ok((picture, ..)) => {
                    let source = Self::key()?;
                    pictures.push((source.clone(), picture));
                    source
                }
                Err(_) => String::new(),
            };
            sources.push(source.into());
        }
        current()?.thumbnails = pictures;
        Ok(Value::list(sources))
    }

    pub(crate) fn take(&self, source: &str) -> Option<Picture> {
        let mut pending = self.0.lock().unwrap();
        if pending
            .preview
            .as_ref()
            .is_some_and(|(key, _)| key == source)
        {
            return pending.preview.take().map(|(_, picture)| picture);
        }
        let index = pending
            .thumbnails
            .iter()
            .position(|(key, _)| key == source)?;
        Some(pending.thumbnails.swap_remove(index).1)
    }
}
