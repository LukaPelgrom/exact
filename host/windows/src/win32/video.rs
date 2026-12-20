//! Copy a frame on the media callback, outside the window and engine threads.
//! The CPU painter applies the same fit, clipping and stacking as for a picture.
use super::{AudioEvent, State};
use display::Picture;
use std::sync::{Arc, Mutex};
use windows::{
    core::{Error, IInspectable, Interface, Result},
    Foundation::TypedEventHandler,
    Graphics::DirectX::Direct3D11::IDirect3DSurface,
    Media::Playback::MediaPlayer,
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::*, IDXGISurface},
        },
        System::WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface,
    },
};

pub(super) fn attach(
    player: &MediaPlayer,
    load: u64,
    mailbox: Arc<Mutex<State>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    finish: Arc<dyn Fn(AudioEvent) + Send + Sync>,
) -> Result<()> {
    player.SetIsVideoFrameServerEnabled(true)?;
    player.SetIsMuted(true)?;
    let reject = finish.clone();
    player.MediaOpened(&TypedEventHandler::<MediaPlayer, IInspectable>::new(
        move |sender, _| {
            if sender.as_ref().is_none_or(|player| {
                dimensions(player)
                    .and_then(|_| player.SetIsMuted(false))
                    .is_err()
            }) {
                reject(AudioEvent::Error);
            }
            Ok(())
        },
    ))?;
    let reader = Mutex::new(None);
    player.VideoFrameAvailable(&TypedEventHandler::<MediaPlayer, IInspectable>::new(
        move |sender, _| {
            let Some(player) = sender.as_ref() else {
                return Ok(());
            };
            let Ok(mut slot) = reader.try_lock() else {
                return Ok(());
            };
            let state = mailbox.lock().unwrap();
            if !state.wants_frame(load) {
                return Ok(());
            }
            let epoch = state.epoch();
            drop(state);
            let mut copy = || -> Result<Picture> {
                if slot.is_none() {
                    *slot = Some(Readback::open(dimensions(player)?)?);
                }
                slot.as_ref().unwrap().read(player)
            };
            let result = copy();
            drop(slot);
            let mut state = mailbox.lock().unwrap();
            if epoch != state.epoch() || !state.wants_frame(load) {
                return Ok(());
            }
            match result {
                Ok(frame) => {
                    if state.frame(load, frame) {
                        drop(state);
                        wake();
                    }
                }
                Err(_) => {
                    drop(state);
                    finish(AudioEvent::Error)
                }
            }
            Ok(())
        },
    ))?;
    Ok(())
}

fn dimensions(player: &MediaPlayer) -> Result<(u32, u32)> {
    let session = player.PlaybackSession()?;
    let w = session.NaturalVideoWidth()?;
    let h = session.NaturalVideoHeight()?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 || w * h > 8_388_608 {
        return Err(Error::empty());
    }
    let scale = (960. / w as f64).min(540. / h as f64).min(1.);
    let fit = |n| ((n as f64 * scale).round() as u32).max(1);
    Ok((fit(w), fit(h)))
}

struct Readback {
    context: ID3D11DeviceContext,
    target: ID3D11Texture2D,
    staging: ID3D11Texture2D,
    width: u32,
    height: u32,
}

impl Readback {
    fn open((width, height): (u32, u32)) -> Result<Self> {
        let mut device = None;
        let mut context = None;
        // SAFETY: use the default adapter and request both interface outputs.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let device = device.ok_or_else(Error::empty)?;
        let context = context.ok_or_else(Error::empty)?;
        // SAFETY: MediaPlayer and the copy callback share this device.
        unsafe {
            let _ = context
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
        }
        let texture = |desc: D3D11_TEXTURE2D_DESC| {
            let mut output = None;
            // SAFETY: the descriptor is complete and there is no initial data.
            unsafe {
                device.CreateTexture2D(&desc, None, Some(&mut output))?;
            }
            output.ok_or_else(Error::empty)
        };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            ..Default::default()
        };
        let target = texture(desc)?;
        let staging = texture(D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..desc
        })?;
        Ok(Self {
            context,
            target,
            staging,
            width,
            height,
        })
    }

    fn read(&self, player: &MediaPlayer) -> Result<Picture> {
        let surface: IDXGISurface = self.target.cast()?;
        // SAFETY: the texture and its DXGI surface live through the copy.
        let target: IDirect3DSurface =
            unsafe { CreateDirect3D11SurfaceFromDXGISurface(&surface)? }.cast()?;
        player.CopyFrameToVideoSurface(&target)?;
        let mut pixels = Vec::with_capacity((self.width * self.height) as usize);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: textures have the same dimensions and format. Map a single
        // readable subresource and consume each row before unmapping it.
        unsafe {
            self.context.CopyResource(&self.staging, &self.target);
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for y in 0..self.height as usize {
                let ptr = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                let row = std::slice::from_raw_parts(ptr.cast::<[u8; 4]>(), self.width as usize);
                pixels.extend(
                    row.iter()
                        .map(|&[b, g, r, _]| u32::from_be_bytes([r, g, b, 255])),
                );
            }
            self.context.Unmap(&self.staging, 0);
        }
        Ok(Picture {
            width: self.width,
            height: self.height,
            pixels,
        })
    }
}
