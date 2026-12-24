use exact_android_tool::{
    build, build_game, generate_world_table, needs_child_order, parse_verify_hybrid_args,
    preflight, read_plan, stage_hybrid, verify_hybrid_apk, Baker, Product, Result,
};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "use exact-android-tool preflight, exact-android-tool package-hybrid <stage> <app-dir> (Windows), exact-android-tool build <hello|reference> <build-directory>, exact-android-tool game <build-directory>, exact-android-tool gen-world-table <app-dir> <out-dir>, exact-android-tool ibex-links <bytecode>, exact-android-tool gen-launch-exls <plan-file> <out-file>, exact-android-tool bake-vectors <plan-file> <out-file>, exact-android-tool stage-native-views <plan-file> <app-dir> <out-dir>, exact-android-tool check-hybrid-entries <apk> | --play-input <stage>, or exact-android-tool verify-hybrid <apk> [--host-dev] [--app-dir <dir>] [--package <pkg>] [--expect-world <name> | --no-world] [--expect-native-views | --no-native-views] [--unstripped-android <so>] [--unstripped-surface <so>] [--allow-cleartext] [--expect-dynamic-colours]";

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [command] if command == "preflight" => {
            preflight()?;
            println!("Android preflight passed");
        }
        [command, directory] if command == "game" => {
            let directory = Path::new(directory);
            let sizes = build_game(directory)?;
            println!("{} {sizes:?}", directory.join("game.apk").display());
        }
        [command, product, directory] if command == "build" => {
            let product = match product.to_str() {
                Some("hello") => Product::Hello,
                Some("reference") => Product::Reference,
                _ => return Err(format!("unsupported Android product {product:?}; {USAGE}")),
            };
            let directory = Path::new(directory);
            let sizes = build(product, directory, &[])?;
            println!("{} {sizes:?}", directory.join(product.apk_name()).display());
        }
        [command, app_dir, out_dir] if command == "gen-world-table" => {
            // The generator resolves the checkout only after it finds a world.
            let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            match generate_world_table(&workspace, Path::new(app_dir), Path::new(out_dir))? {
                Some(gen) => {
                    let mode = match gen.baker {
                        Baker::Shaders => "shaders",
                        Baker::Assets => "assets",
                        Baker::Standalone => "standalone",
                    };
                    println!("world_baker={mode}");
                    println!(
                        "world_manifest={}",
                        gen.package_dir.join("Cargo.toml").display()
                    );
                    println!("world_package={}", gen.spec.package);
                    println!("world_stem={}", gen.spec.stem);
                    println!("manifest={}", gen.manifest.display());
                }
                None => {
                    println!("world_none=1");
                }
            }
        }
        [command, file] if command == "ibex-links" => {
            let ibc = std::fs::read(file)
                .map_err(|e| format!("read {}: {e}", Path::new(file).display()))?;
            print!("{}", exact_js_ibex::links::for_module(&ibc));
        }
        [command, plan_file, out_file] if command == "gen-launch-exls" => {
            let plan = std::fs::read(plan_file)
                .map_err(|e| format!("read plan {}: {e}", Path::new(plan_file).display()))?;
            if let Some(exls) = exact_loader::exls::encode_for_plan(&plan) {
                std::fs::write(out_file, &exls)
                    .map_err(|e| format!("write exls {}: {e}", Path::new(out_file).display()))?;
                println!("exls_bytes={}", exls.len());
            } else {
                println!("exls_none=1");
            }
        }
        [command, plan_file, out_file] if command == "bake-vectors" => {
            let plan = read_plan(Path::new(plan_file))?;
            let baked = exact_vector::bake_android(&plan)
                .map_err(|e| format!("bake vectors {}: {e}", Path::new(plan_file).display()))?;
            std::fs::write(out_file, &baked)
                .map_err(|e| format!("write vectors {}: {e}", Path::new(out_file).display()))?;
            println!("vectors_bytes={}", baked.len());
        }
        [command, plan_file, app_dir, out_dir] if command == "stage-native-views" => {
            let plan = read_plan(Path::new(plan_file))?;
            let (count, min_sdk) = stage_hybrid(&plan, Path::new(app_dir), Path::new(out_dir))?;
            println!("staged_native_views={count}");
            println!("min_sdk={min_sdk}");
            let inputs = exact_android_tool::uses_single_line_inputs(&plan);
            println!("single_line_inputs={}", u8::from(inputs));
            let limited = exact_core_plan::native_tables::uses_field_length(&plan);
            println!("field_length={}", u8::from(limited));
            println!("keyboard={}", u8::from(exact_android_tool::uses_ime(&plan)));
            println!("child_order={}", u8::from(needs_child_order(&plan)));
            let backdrop = exact_android_tool::needs_material_backdrop(&plan);
            println!("material_backdrop={}", u8::from(backdrop));
            println!(
                "gestures={}",
                u8::from(exact_android_tool::needs_gestures(&plan))
            );
            use exact_plan::{input::TEXT_ROOT_TABLES, Plan};
            let fixed = exact_core_plan::plain_text_root(&plan)
                && Plan::decode_product::<TEXT_ROOT_TABLES, false>(&plan.encode()).is_ok();
            println!("text_root={}", u8::from(fixed));
            let offset = exact_android_tool::reads_utc_offset(&plan);
            println!("offset_wake={}", u8::from(offset));
        }
        #[cfg(windows)]
        [command, stage, app] if command == "package-hybrid" => {
            let stage = Path::new(stage);
            let sizes = exact_android_tool::package_hybrid(stage, Path::new(app))?;
            println!("{} {sizes:?}", stage.join("signed.apk").display());
        }
        [command, flag, stage] if command == "check-hybrid-entries" && flag == "--play-input" => {
            exact_android_tool::check_play_input(Path::new(stage))?;
        }
        [command, apk] if command == "check-hybrid-entries" => {
            exact_android_tool::check_hybrid_entries(Path::new(apk))?;
        }
        [command, rest @ ..] if command == "verify-hybrid" => {
            let opts = parse_verify_hybrid_args(rest, USAGE)?;
            let sizes = verify_hybrid_apk(&opts)?;
            println!("{} {sizes:?}", opts.apk.display());
        }
        _ => return Err(format!("unsupported Android arguments {args:?}; {USAGE}")),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("exact-android-tool: {error}");
            ExitCode::FAILURE
        }
    }
}
