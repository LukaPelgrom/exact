static ExactOwnerSample g_owner;
static int g_owner_calls;
static int g_second_calls;
int probe_second_calls(void) { return g_second_calls; }
static float g_owner_keyboard = -1;
float probe_owner_keyboard(void) { return g_owner_keyboard; }
static bool g_cover = true;
void probe_contain(void) { g_cover = false; }
void probe_cover(void) { g_cover = true; }
int probe_owner_calls(void) { return g_owner_calls; }
ExactOwnerSample probe_owner(void) { return g_owner; }
int32_t exact_session_update_owner(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample) {
    if (!sample || id.generation != 2) return -1;
    if (id.node == 8 && sample->width == 220) {
        g_second_calls++;
        return 1;
    }
    if (id.node != 7) return -1;
    g_owner = *sample;
    g_owner_calls++;
    return sample->cover ? 0 : 1;
}
int32_t exact_session_update_owner_with_keyboard(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample, float keyboard) {
    g_owner_keyboard = keyboard;
    return exact_session_update_owner(s, id, sample);
}
static float g_min_left = -1, g_min_right = -1, g_first_top = -1;
float probe_first_top(void) { return g_first_top; }
float probe_min_left(void) { return g_min_left; }
float probe_min_right(void) { return g_min_right; }
int32_t exact_session_update_controller(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample, ExactControllerMargins margins, const float *keyboard) {
    g_min_left = margins.left;
    g_min_right = margins.right;
    g_first_top = margins.first_section_top;
    g_owner_keyboard = keyboard ? *keyboard : -1;
    return exact_session_update_owner(s, id, sample);
}
static ExactLayoutRegions g_regions;
ExactLayoutRegions probe_regions(void) { return g_regions; }
int32_t exact_session_update_controller_regions(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample, ExactControllerMargins margins, const float *keyboard, const ExactLayoutRegions *regions) {
    if (!regions) return -1;
    g_regions = *regions;
    return exact_session_update_controller(s, id, sample, margins, keyboard);
}

static ExactNativeBand g_chain[16];
static size_t g_count;
ExactNativeBand probe_band(size_t i) {
    return i < g_count ? g_chain[i] : (ExactNativeBand){0};
}
int32_t exact_session_update_controller_chain(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample, ExactControllerMargins margins, const float *keyboard, const ExactLayoutRegions *regions, const ExactNativeBand *chain, size_t count) {
    if (count > 16 || !chain || !count) return -1;
    g_count = count;
    memcpy(g_chain, chain, count * sizeof(*chain));
    return exact_session_update_controller_regions(s, id, sample, margins, keyboard, regions);
}

int32_t exact_session_resize_placed_chain(void *s, const ExactViewportSample *sample, float gap, const ExactNativeBand *chain, size_t count) {
    if (count > 16 || !chain || !count) return -1;
    g_count = count;
    memcpy(g_chain, chain, count * sizeof(*chain));
    return exact_session_resize_placed(s, sample, gap);
}

static uint8_t view_fields = 3;
void probe_view_fields(uint8_t fields) { view_fields = fields; }
static ExactLayoutRegions view_regions;
static ExactSafeAreaInsets view_guide;
ExactLayoutRegions probe_view_regions(void) { return view_regions; }
ExactSafeAreaInsets probe_guide(void) { return view_guide; }
uint8_t exact_session_next_view_geometry(void *s, size_t *cursor, ExactContentOwnerId *out) {
    if (*cursor != 0) return 0;
    *cursor = 1;
    *out = (ExactContentOwnerId){.node = 93, .generation = 2};
    return view_fields;
}
int32_t exact_session_update_view_geometry(void *s, uint64_t revision, ExactContentOwnerId id, const ExactLayoutRegions *regions, const ExactSafeAreaInsets *guide) {
    if (id.node != 93 || id.generation != 2) return -1;
    bool changed = regions || guide || view_regions.present || view_guide.left != 0;
    view_regions = regions ? *regions : (ExactLayoutRegions){0};
    view_guide = guide ? *guide : (ExactSafeAreaInsets){0};
    return changed;
}

static ExactScrollMeasurement g_scroll;
static int g_scroll_calls;
static uint8_t g_scroll_fields;
static bool g_scroll_measured;
static uint32_t g_scroll_generation;
void probe_scroll_mount(uint32_t generation) {
    g_scroll_generation = generation;
    g_scroll_measured = false;
}
void probe_scroll_fields(uint8_t fields) {
    if (fields != g_scroll_fields) g_scroll_measured = false;
    g_scroll_fields = fields;
}
ExactScrollMeasurement probe_scroll(void) { return g_scroll; }
int probe_scroll_calls(void) { return g_scroll_calls; }

int32_t exact_session_next_scroll_sample(void *s, size_t *cursor, ExactContentOwnerId *id,
                                         uint8_t *fields, ExactScrollMeasurement *prior) {
    if ((*cursor)++ != 0 || !g_scroll_fields) return 0;
    *id = (ExactContentOwnerId){.node = 94, .generation = g_scroll_generation};
    *fields = g_scroll_fields;
    if (!g_scroll_measured) return 1;
    *prior = g_scroll;
    return 2;
}

int32_t exact_session_update_scroll_geometry(void *s, uint64_t rev, ExactContentOwnerId id,
                                             const ExactScrollMeasurement *sample) {
    if (id.node != 94 || id.generation != g_scroll_generation) return -1;
    g_scroll_calls++;
    g_scroll_measured = sample != NULL;
    g_scroll = sample ? *sample : (ExactScrollMeasurement){0};
    return 1;
}

int32_t exact_session_resize_native(void *s, const ExactViewportSample *sample, float gap, const ExactNativeBand *chain, size_t count, const ExactReservedRegions *reserved) {
    return -1;
}

int32_t exact_session_update_controller_native(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample, ExactControllerMargins margins, const float *keyboard, const ExactLayoutRegions *regions, const ExactNativeBand *chain, size_t count, const ExactReservedRegions *reserved) {
    return -1;
}
