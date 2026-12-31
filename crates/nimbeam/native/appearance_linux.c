// Reads the desktop's color scheme and wish for less motion from the settings portal, and signals when they change.
// libdbus is loaded when the app starts, so building needs none of its files.
#include <dlfcn.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct DBusConnection DBusConnection;
typedef struct DBusMessage DBusMessage;
// At least as large as libdbus's own DBusMessageIter.
typedef struct { _Alignas(16) unsigned char space[256]; } Iter;

#define DBUS_BUS_SESSION 0
#define DBUS_TYPE_INVALID 0
#define DBUS_TYPE_STRING 's'
#define DBUS_TYPE_UINT32 'u'
#define DBUS_TYPE_VARIANT 'v'

#define FUNCTIONS(F) \
    F(DBusConnection *, dbus_bus_get_private, (int, void *)) \
    F(void, dbus_bus_add_match, (DBusConnection *, const char *, void *)) \
    F(void, dbus_connection_set_exit_on_disconnect, (DBusConnection *, uint32_t)) \
    F(void, dbus_connection_flush, (DBusConnection *)) \
    F(uint32_t, dbus_connection_get_unix_fd, (DBusConnection *, int *)) \
    F(uint32_t, dbus_connection_read_write, (DBusConnection *, int)) \
    F(DBusMessage *, dbus_connection_pop_message, (DBusConnection *)) \
    F(DBusMessage *, dbus_connection_send_with_reply_and_block, (DBusConnection *, DBusMessage *, int, void *)) \
    F(DBusMessage *, dbus_message_new_method_call, (const char *, const char *, const char *, const char *)) \
    F(uint32_t, dbus_message_append_args, (DBusMessage *, int, ...)) \
    F(uint32_t, dbus_message_is_signal, (DBusMessage *, const char *, const char *)) \
    F(void, dbus_message_unref, (DBusMessage *)) \
    F(uint32_t, dbus_message_iter_init, (DBusMessage *, Iter *)) \
    F(int, dbus_message_iter_get_arg_type, (Iter *)) \
    F(void, dbus_message_iter_recurse, (Iter *, Iter *)) \
    F(void, dbus_message_iter_get_basic, (Iter *, void *))

#define DECLARE(result, name, arguments) static result (*p_##name) arguments;
FUNCTIONS(DECLARE)

static DBusConnection *bus;
static uint32_t dark, still;

static bool load(void) {
    void *lib = dlopen("libdbus-1.so.3", RTLD_NOW | RTLD_LOCAL);
    if (!lib) return false;
#define FIND(result, name, arguments) if (!(p_##name = (result (*) arguments)dlsym(lib, #name))) return false;
    FUNCTIONS(FIND)
    return true;
}

// Asks the portal whether `key` is 1. No answer keeps the last value.
static void ask(const char *key, uint32_t *answer) {
    const char *group = "org.freedesktop.appearance";
    DBusMessage *call = p_dbus_message_new_method_call("org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings", "Read");
    if (!call) return;
    DBusMessage *reply = NULL;
    if (p_dbus_message_append_args(call, DBUS_TYPE_STRING, &group, DBUS_TYPE_STRING, &key, DBUS_TYPE_INVALID)) {
        reply = p_dbus_connection_send_with_reply_and_block(bus, call, 1000, NULL);
    }
    p_dbus_message_unref(call);
    if (!reply) return;
    // The number is inside one or two variants.
    Iter at, in;
    if (p_dbus_message_iter_init(reply, &at)) {
        while (p_dbus_message_iter_get_arg_type(&at) == DBUS_TYPE_VARIANT) {
            p_dbus_message_iter_recurse(&at, &in);
            at = in;
        }
        if (p_dbus_message_iter_get_arg_type(&at) == DBUS_TYPE_UINT32) {
            uint32_t value = 0;
            p_dbus_message_iter_get_basic(&at, &value);
            *answer = value == 1;
        }
    }
    p_dbus_message_unref(reply);
}

// A descriptor that becomes readable after each change, or -1.
int32_t nimbeam_appearance_fd(void) {
    if (!bus) {
        if (!load() || !(bus = p_dbus_bus_get_private(DBUS_BUS_SESSION, NULL))) return -1;
        p_dbus_connection_set_exit_on_disconnect(bus, 0);
        p_dbus_bus_add_match(bus, "type='signal',interface='org.freedesktop.portal.Settings',member='SettingChanged',"
            "arg0='org.freedesktop.appearance'", NULL);
        p_dbus_connection_flush(bus);
        ask("color-scheme", &dark);
        ask("reduced-motion", &still);
    }
    int fd = -1;
    return p_dbus_connection_get_unix_fd(bus, &fd) ? fd : -1;
}

// 1 when the desktop asks for dark windows. Takes back the signal of the last change.
uint32_t nimbeam_dark(void) {
    if (!bus && nimbeam_appearance_fd() < 0) return 0;
    p_dbus_connection_read_write(bus, 0);
    bool changed = false;
    for (DBusMessage *m; (m = p_dbus_connection_pop_message(bus)); p_dbus_message_unref(m)) {
        if (p_dbus_message_is_signal(m, "org.freedesktop.portal.Settings", "SettingChanged")) changed = true;
    }
    if (changed) {
        ask("color-scheme", &dark);
        ask("reduced-motion", &still);
    }
    return dark;
}

// 1 when the desktop asks for less motion, as of the last `nimbeam_dark`.
uint32_t nimbeam_still(void) {
    return still;
}

#include <string.h>

uint64_t nimbeam_font_families(uint8_t *out, size_t cap) {
    typedef struct { int nfont, sfont; void **fonts; } FontSet;
    void *lib = dlopen("libfontconfig.so.1", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) return 0;
    void *(*pattern)(void) = dlsym(lib, "FcPatternCreate");
    void *(*fields)(const char *, ...) = dlsym(lib, "FcObjectSetBuild");
    FontSet *(*list)(void *, void *, void *) = dlsym(lib, "FcFontList");
    int (*get)(void *, const char *, int, unsigned char **) = dlsym(lib, "FcPatternGetString");
    void (*free_list)(FontSet *) = dlsym(lib, "FcFontSetDestroy");
    void (*free_pattern)(void *) = dlsym(lib, "FcPatternDestroy");
    void (*free_fields)(void *) = dlsym(lib, "FcObjectSetDestroy");
    size_t n = 0;
    if (pattern && fields && list && get && free_list && free_pattern && free_fields) {
        void *p = pattern(), *f = fields("family", NULL);
        FontSet *set = p && f ? list(NULL, p, f) : NULL;
        if (set) {
            for (int i = 0; i < set->nfont; i++) {
                unsigned char *s = NULL;
                if (get(set->fonts[i], "family", 0, &s) != 0 || !s) continue;
                size_t len = strlen((char *)s);
                if (len >= cap - n) continue;
                memcpy(out + n, s, len);
                n += len;
                for (int j = 1; get(set->fonts[i], "family", j, &s) == 0 && s; j++) {
                    len = strlen((char *)s);
                    if (!len || len + 1 >= cap - n) continue;
                    out[n++] = '\t';
                    memcpy(out + n, s, len);
                    n += len;
                }
                out[n++] = '\n';
            }
            free_list(set);
        }
        if (p) free_pattern(p);
        if (f) free_fields(f);
    }
    dlclose(lib);
    return n;
}
