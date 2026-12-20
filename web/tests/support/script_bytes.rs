use std::path::Path;

#[path = "activation.rs"]
pub mod activation;

pub fn inline_script_sizes(root: &Path, file: &str) -> Vec<u64> {
    let html = activation::document(root, file);
    let scripts = html
        .split("<script")
        .skip(1)
        .map(|tag| {
            let (_, body) = tag.split_once('>').unwrap();
            body.split_once("</script>").unwrap().0
        })
        .filter(|body| !body.is_empty());
    scripts
        .map(|script| {
            let encoder = brotlic::BrotliEncoderOptions::new()
                .quality(brotlic::Quality::best())
                .window_size(brotlic::WindowSize::new(22).unwrap())
                .build()
                .unwrap();
            std::io::copy(
                &mut brotlic::CompressorReader::with_encoder(encoder, script.as_bytes()),
                &mut std::io::sink(),
            )
            .unwrap()
        })
        .collect()
}

pub fn script_failures(name: &str, sizes: &[u64], ceilings: &[u64]) -> Vec<String> {
    let mut failures = Vec::new();
    if sizes.len() > ceilings.len() {
        failures.push(format!(
            "{name}: {} scripts exceed the {} recorded",
            sizes.len(),
            ceilings.len()
        ));
    }
    for (index, (&size, &ceiling)) in sizes.iter().zip(ceilings).enumerate() {
        if size > ceiling {
            failures.push(format!(
                "{name}: script {} uses {size} B Brotli, limit {ceiling} B",
                index + 1
            ));
        }
    }
    failures
}
