#include <dlfcn.h>
#include <pthread.h>
#include "pictures.h"

#define FUNCTIONS(F) \
    F(void *, gdk_pixbuf_loader_new_with_type, (const char *, void **)) \
    F(void, gdk_pixbuf_loader_set_size, (void *, int, int)) \
    F(int, gdk_pixbuf_loader_write, (void *, const uint8_t *, size_t, void **)) \
    F(int, gdk_pixbuf_loader_close, (void *, void **)) \
    F(void *, gdk_pixbuf_loader_get_pixbuf, (void *)) \
    F(const char *, gdk_pixbuf_get_option, (void *, const char *)) \
    F(void *, gdk_pixbuf_apply_embedded_orientation, (void *)) \
    F(int, gdk_pixbuf_get_width, (void *)) \
    F(int, gdk_pixbuf_get_height, (void *)) \
    F(void *, gdk_pixbuf_new_from_data, (uint8_t *, int, int, int, int, int, int, void *, void *)) \
    F(void, gdk_pixbuf_scale, (void *, void *, int, int, int, int, double, double, double, double, int)) \
    F(unsigned long, g_signal_connect_data, (void *, const char *, void (*)(void *, int, int, void *), void *, void *, int)) \
    F(void, g_object_unref, (void *))

#define DECLARE(result, name, args) static result (*name) args;
FUNCTIONS(DECLARE)
static pthread_once_t once = PTHREAD_ONCE_INIT;
static int available;

static void load(void) {
    void *lib = dlopen("libgdk_pixbuf-2.0.so.0", RTLD_NOW | RTLD_LOCAL);
    if (!lib) return;
#define FIND(result, name, args) if (!(name = (result (*) args)dlsym(lib, #name))) return;
    FUNCTIONS(FIND)
    available = 1;
}

typedef struct { Canvas canvas; int w, h, valid; } Request;

static void prepared(void *loader, int w, int h, void *data) {
    Request *r = data;
    r->valid = valid_size(w, h);
    if (!r->valid) {
        gdk_pixbuf_loader_set_size(loader, 1, 1);
        return;
    }
    r->w = w;
    r->h = h;
    // The orientation is known only after loading, so the size is enough for both directions.
    Placement p = placement(r->canvas, w, h), turned = placement(r->canvas, h, w);
    if (turned.h > p.w) p = (Placement){0, 0, turned.h, turned.w};
    if (p.w < w && p.h < h) gdk_pixbuf_loader_set_size(loader, p.w, p.h);
}

static int decode(Canvas c, const uint8_t *bytes, size_t len, Placement *p) {
    const char *type;
    if (!memcmp(bytes, "\211PNG\r\n\032\n", 8)) type = "png";
    else if (!memcmp(bytes, "\377\330\377", 3)) type = "jpeg";
    else if (!memcmp(bytes, "GIF87a", 6) || !memcmp(bytes, "GIF89a", 6)) type = "gif";
    else if (!memcmp(bytes, "RIFF", 4) && !memcmp(bytes + 8, "WEBP", 4)) type = "webp";
    else return 0;
    pthread_once(&once, load);
    if (!available) return 0;
    void *loader = gdk_pixbuf_loader_new_with_type(type, NULL);
    if (!loader) return 0;
    Request request = {c, 0, 0, 0};
    int ok = g_signal_connect_data(loader, "size-prepared", prepared, &request, NULL, 0) &&
             gdk_pixbuf_loader_write(loader, bytes, len, NULL);
    ok = gdk_pixbuf_loader_close(loader, NULL) && ok && request.valid;
    void *stored = ok ? gdk_pixbuf_loader_get_pixbuf(loader) : NULL;
    void *image = stored ? gdk_pixbuf_apply_embedded_orientation(stored) : NULL;
    void *target = image ? gdk_pixbuf_new_from_data(c.pixels, 0, 1, 8, c.width, c.height, c.width * 4, NULL, NULL) : NULL;
    if (target) {
        const char *orientation = gdk_pixbuf_get_option(stored, "orientation");
        *p = orientation && *orientation >= '5' ? placement(c, request.h, request.w)
                                                : placement(c, request.w, request.h);
        gdk_pixbuf_scale(image, target, p->x > 0 ? p->x : 0, p->y > 0 ? p->y : 0,
                         p->w < c.width ? p->w : c.width, p->h < c.height ? p->h : c.height,
                         p->x, p->y, (double)p->w / gdk_pixbuf_get_width(image),
                         (double)p->h / gdk_pixbuf_get_height(image), 2);
        g_object_unref(target);
        for (int i = 0; i < c.width * c.height * 4; i += 4)
            for (int k = 0; k < 3; ++k) c.pixels[i + k] = (c.pixels[i + k] * c.pixels[i + 3] + 127) / 255;
    }
    if (image) g_object_unref(image);
    g_object_unref(loader);
    return target != NULL;
}
