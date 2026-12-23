use super::{super::PicturePreview, *};
use exact_plan::Value;

// Probe the installed codec independently, without the preview's format
// selection or scaler. Some installations can read headers but not pixels.
unsafe fn pixel(bytes: &[u8]) -> windows::core::Result<()> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let stream = factory.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let decoder = factory.CreateDecoderFromStream(
        &stream,
        std::ptr::null(),
        WICDecodeMetadataCacheOnDemand,
    )?;
    let frame = decoder.GetFrame(0)?;
    let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &frame)?;
    let rect = WICRect {
        X: 0,
        Y: 0,
        Width: 1,
        Height: 1,
    };
    source.CopyPixels(&rect, 4, &mut [0; 4])
}

fn available(bytes: &[u8]) -> windows::core::Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let result = pixel(bytes);
        CoUninitialize();
        result
    }
}

#[test]
fn seeded_wic_samples_local_photos_before_publication() {
    let local = PicturePreview::local_files();
    // Solid red, encoded from a 1152 by 576 color source.
    let mut heix = *include_bytes!("red.heic");
    heix[8..12].copy_from_slice(b"heix");
    let mut mif1 = heix;
    mif1[8..12].copy_from_slice(b"mif1");
    for (format, bytes) in [
        ("HEIX", heix.as_slice()),
        ("MIF1", mif1.as_slice()),
        ("HEIC", include_bytes!("red.heic").as_slice()),
        ("AVIF", include_bytes!("red.avif").as_slice()),
    ] {
        let available = available(bytes);
        assert!(PicturePreview::default().publish(bytes).is_err());
        assert!(local.publish(&bytes[..32]).is_err());
        local.begin_thumbnails(1);
        let Value::List(keys) = local
            .thumbnails(1, &["bad".into(), "photo".into()], |id| {
                Ok(if id == "bad" {
                    bytes[..32].to_vec()
                } else {
                    bytes.to_vec()
                })
            })
            .unwrap()
        else {
            panic!("expected thumbnail keys")
        };
        assert_eq!(keys[0].as_str(), Some(""));
        let thumbnail = keys[1].as_str().unwrap();
        if let Err(error) = available {
            eprintln!("{format} unavailable on this host: {error}");
            assert!(thumbnail.is_empty());
            assert!(local.publish(bytes).unwrap_err().contains("Windows"));
            continue;
        }
        let (key, w, h) = local.publish(bytes).unwrap();
        assert_eq!((w, h), (1152, 576));
        for (source, width) in [(thumbnail, 192), (key.as_str(), 1024)] {
            let picture = local.take(source).unwrap();
            assert_eq!((picture.width, picture.height), (width, width / 2));
            let [red, green, blue, alpha] = picture.pixels[0].to_be_bytes();
            assert!(red > 240 && green < 15 && blue < 15 && alpha == 255);
            eprintln!(
                "{format} decoded at {} by {}",
                picture.width, picture.height
            );
        }
    }
}

#[test]
fn seeded_wic_reads_only_still_brands_from_a_file_grant() {
    let local = PicturePreview::local_files();
    for bytes in [
        include_bytes!("red.heic").as_slice(),
        include_bytes!("red.avif").as_slice(),
    ] {
        assert!(heif(bytes));
        // A sequence, a video and a brand that names no codec.
        for brand in [b"avis", b"mp42", b"miaf"] {
            let mut other = bytes.to_vec();
            other[8..12].copy_from_slice(brand);
            assert!(!heif(&other));
            assert!(local.publish(&other).is_err(), "{}", brand.escape_ascii());
        }
        let mut long = bytes.to_vec();
        long.resize((8 << 20) + 1, 0);
        assert!(!heif(&long));
        #[cfg(feature = "embedded-pictures")]
        {
            use base64::{engine::general_purpose::STANDARD, Engine};
            assert!(local.embedded(&STANDARD.encode(bytes)).is_err());
        }
    }
    // The length and the text of a JPEG comment can spell a brand.
    assert!(!heif(b"\xff\xd8\xff\xfeftypheic"));
}

#[test]
fn seeded_wic_turns_and_mirrors_a_photo_as_its_file_says() {
    // Stored 128 by 64 with red and blue above green and white, and an `irot`
    // box. An `imir` box has the same length, so a copy of the file can ask for
    // any turn, counted in quarters anticlockwise, or for either mirror.
    let color = |p: &[u8]| match [p[0] > 128, p[1] > 128, p[2] > 128] {
        [true, false, false] => 'r',
        [false, true, false] => 'g',
        [false, false, true] => 'b',
        [true, true, true] => 'w',
        _ => '?',
    };
    for (format, bytes) in [
        ("HEIC", include_bytes!("quarters.heic").as_slice()),
        ("AVIF", include_bytes!("quarters.avif").as_slice()),
    ] {
        if let Err(error) = available(bytes) {
            eprintln!("{format} unavailable on this host: {error}");
            continue;
        }
        let at = bytes.windows(4).position(|w| w == b"irot").unwrap();
        for (kind, value, corners) in [
            (b"irot", 0, "rbgw"),
            (b"irot", 1, "bwrg"),
            (b"irot", 2, "wgbr"),
            (b"irot", 3, "grwb"),
            (b"imir", 0, "gwrb"),
            (b"imir", 1, "brwg"),
        ] {
            let mut file = bytes.to_vec();
            file[at..at + 4].copy_from_slice(kind);
            file[at + 4] = value;
            let (raster, w, h) = decode(&file, 32).unwrap();
            let case = format!("{format} {} {value}", kind.escape_ascii());
            let upright = kind == b"irot" && value % 2 == 1;
            let turned = |w, h| if upright { (h, w) } else { (w, h) };
            assert_eq!((w, h), turned(128, 64), "{case}");
            assert_eq!((raster.width, raster.height), turned(32, 16), "{case}");
            let (w, h) = (raster.width as usize, raster.height as usize);
            let pixel = |x, y| color(&raster.rgba[(y * w + x) * 4..]);
            let shown = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)];
            let shown = shown.map(|(x, y)| pixel(x, y)).iter().collect::<String>();
            assert_eq!(shown, corners, "{case}");
        }
        eprintln!("{format} turned and mirrored");
    }
}

#[test]
fn seeded_wic_refuses_a_large_frame_before_reading_its_pixels() {
    let fit = |w, h, limit| target((w, h), limit);
    assert_eq!(fit(8192, 2048, 192), Some((192, 48)));
    assert_eq!(fit(4096, 4096, 1024), Some((1024, 1024)));
    assert_eq!(fit(100, 50, 192), Some((100, 50)));
    for (w, h) in [(0, 1), (1, 0), (8193, 1), (1, 8193), (4096, 4097)] {
        assert_eq!(fit(w, h, 192), None);
    }
    // Solid red, 6000 by 4000. Only the check returns this error: a codec that
    // fails on the pixels reports one of its own.
    let bytes = include_bytes!("large.heic");
    if let Err(error) = available(bytes) {
        eprintln!("HEIC unavailable on this host: {error}");
        return;
    }
    let refused = decode(bytes, 192).map(|_| ()).unwrap_err();
    assert_eq!(refused.code(), E_INVALIDARG);
}

#[test]
fn seeded_wic_decodes_in_the_apartment_of_its_caller() {
    let bytes = include_bytes!("quarters.heic").as_slice();
    if let Err(error) = available(bytes) {
        eprintln!("HEIC unavailable on this host: {error}");
        return;
    }
    // Test threads are reused, so give the apartment one of its own.
    let caller = std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let first = decode(bytes, 32).map(|(raster, ..)| raster.width);
        let second = decode(bytes, 32).map(|(raster, ..)| raster.width);
        // Still inside the apartment: another model is refused.
        let kept = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoUninitialize();
        (first.unwrap(), second.unwrap(), kept)
    });
    let changed = windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    assert_eq!(caller.join().unwrap(), (16, 16, changed));
}
