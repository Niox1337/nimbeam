#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum { COVER, CONTAIN, TILE, CENTER };

typedef struct {
    int width, height, fit;
    float scale;
    uint8_t *pixels;
} Canvas;

typedef struct { int x, y, w, h; } Placement;

static int valid_size(uint64_t w, uint64_t h) {
    return w && h && w <= 8192 && h <= 8192;
}

static Placement placement(Canvas c, int w, int h) {
    double x = (double)c.width / w, y = (double)c.height / h;
    double scale = c.fit == COVER ? fmax(x, y) : c.fit == CONTAIN ? fmin(x, y) : c.scale;
    int dw = (int)fmax(1, round(w * scale)), dh = (int)fmax(1, round(h * scale));
    return (Placement){c.fit == TILE ? 0 : (c.width - dw) / 2,
                       c.fit == TILE ? 0 : (c.height - dh) / 2, dw, dh};
}

// Each decoder draws one premultiplied image into the visible part of the canvas.
static int decode(Canvas c, const uint8_t *bytes, size_t len, Placement *p);

int32_t nimbeam_picture(const uint8_t *bytes, size_t len, int w, int h, int fit,
                        float scale, uint8_t *out, int *dw, int *dh) {
    Placement p = {0};
    if (!valid_size(w, h) || len < 12 || len > 64 * 1024 * 1024 ||
        !(scale > 0 && scale <= 3) || fit < 0 || fit > CENTER ||
        !decode((Canvas){w, h, fit, scale, out}, bytes, len, &p)) return 0;
    *dw = p.w;
    *dh = p.h;
    return 1;
}
