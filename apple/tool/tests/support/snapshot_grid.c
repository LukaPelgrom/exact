// These fixtures supply pixel-aligned frames. Keep their geometry unchanged.
const uint32_t *exact_snapshot_grid_update(
    void *s, const void *revision, double scale, const uint32_t *dirty, size_t len, size_t *count
) {
    (void)s; (void)revision; (void)scale; (void)dirty; (void)len;
    *count = 0;
    return NULL;
}
ExactPixelRect exact_snapshot_pixel_rect(const void *s, int64_t parent, ExactPixelRect rect) {
    (void)s; (void)parent;
    return rect;
}
