printf '%s' "$world_game" > "$stage/assets/world.name"
if [ -z "${EXACT_SPIRV_VAL:-}" ] && command -v bun >/dev/null 2>&1; then
    eval "$(bun "$root/gpu/scripts/vulkan-environment.mjs")"
fi
world_manifest=$(sed -n 's/^world_manifest=//p' "$stage/world-table.meta")
world_baker=$(sed -n 's/^world_baker=//p' "$stage/world-table.meta")
shaders="$stage/assets/$world_game.shaders"
assets="$stage/assets/$world_game.assets"
bake_world() {
    cargo run --offline --manifest-path "$world_manifest" -p "$world_crate" \
        --example bake_shaders -- "$@" || {
        echo "Vulkan bake failed for $world_crate ($world_manifest)" >&2
        exit 1
    }
}
case "$world_baker" in
    shaders|assets)
        set -- --contract vulkan "$shaders" --meta "$stage/bake.meta"
        if [ "$world_baker" = assets ]; then
            bake_world --bake-assets "$assets"
            set -- "$@" --assets "$assets"
        fi
        bake_world "$@"
        ;;
    standalone)
        cargo run --offline --manifest-path "$root/game/Cargo.toml" \
            -p exact-game-android --example bake_shaders -- \
            --game "$world_game" --out "$shaders" --meta "$stage/bake.meta"
        ;;
    *)
        echo "Missing shader baker for $world_crate in $stage/world-table.meta" >&2
        exit 2
        ;;
esac
bake_renderer=$(awk -F= '$1=="renderer"{print $2}' "$stage/bake.meta")
bundle_sha=$(awk -F= '$1=="bundle_sha256"{print $2}' "$stage/bake.meta")
manifest_sha=$(awk -F= '$1=="manifest_sha256"{print $2}' "$stage/bake.meta")
if [ "$bake_renderer" != "baked" ] || [ -z "$bundle_sha" ] || [ -z "$manifest_sha" ]; then
    echo "$world_crate shader bake metadata $stage/bake.meta did not produce a valid baked bundle pin" >&2
    cat "$stage/bake.meta" >&2 || true
    exit 1
fi
export EXACT_VULKAN_BUNDLE_SHA256="$bundle_sha"
export EXACT_VULKAN_MANIFEST_SHA256="$manifest_sha"
