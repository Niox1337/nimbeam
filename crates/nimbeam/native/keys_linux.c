#define _DEFAULT_SOURCE
#include <dlfcn.h>
#include <pthread.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

typedef struct { void *data; } List;
typedef struct { uint32_t domain; int code; } Error;
enum { SEARCH_UNLOCK = 4, SEARCH_LOAD_SECRETS = 8, IS_LOCKED = 2 };

#define FUNCTIONS(F) \
    F(void *, secret_schema_new, (const char *, int, ...)) \
    F(void, secret_schema_unref, (void *)) \
    F(void *, secret_attributes_build, (const void *, ...)) \
    F(void *, secret_value_new, (const char *, ptrdiff_t, const char *)) \
    F(int, secret_service_store_sync, (void *, const void *, void *, const char *, const char *, void *, void *, Error **)) \
    F(List *, secret_service_search_sync, (void *, const void *, void *, int, void *, Error **)) \
    F(int, secret_item_get_locked, (void *)) \
    F(int, secret_item_delete_sync, (void *, void *, Error **)) \
    F(void *, secret_item_get_secret, (void *)) \
    F(const char *, secret_value_get, (void *, size_t *)) \
    F(void, secret_value_unref, (void *)) \
    F(uint32_t, secret_error_get_quark, (void)) \
    F(void, g_error_free, (Error *)) \
    F(void, g_object_unref, (void *)) \
    F(void, g_list_free_full, (List *, void (*)(void *))) \
    F(void, g_hash_table_unref, (void *))

#define DECLARE(result, name, arguments) static result (*p_##name) arguments;
FUNCTIONS(DECLARE)

// Only the credential worker calls libsecret. Its registered GLib types stay loaded.
static pthread_once_t once = PTHREAD_ONCE_INIT;
static int loaded;

static void load(void) {
    void *lib = dlopen("libsecret-1.so.0", RTLD_NOW | RTLD_LOCAL);
    if (!lib) return;
#define FIND(result, name, arguments) if (!(p_##name = (result (*) arguments)dlsym(lib, #name))) return;
    FUNCTIONS(FIND)
    loaded = 1;
}

static int32_t read_or_delete(void *schema, void *attrs, int remove,
                              uint8_t *out, uint64_t cap, Error **error) {
    int flags = SEARCH_UNLOCK | (remove ? 0 : SEARCH_LOAD_SECRETS);
    List *items = p_secret_service_search_sync(NULL, schema, attrs, flags, NULL, error);
    if (!items) return *error ? -6 : -1;
    void *item = items->data;
    int32_t result = -6;
    // Search also returns locked items when the unlock prompt is declined.
    if (p_secret_item_get_locked(item)) result = -2;
    else if (remove) result = p_secret_item_delete_sync(item, NULL, error) ? 0 : -2;
    else {
        void *value = p_secret_item_get_secret(item);
        if (value) {
            size_t size = 0;
            const char *bytes = p_secret_value_get(value, &size);
            result = -4;
            if (bytes && size && size <= cap && size <= 4096) {
                memcpy(out, bytes, size);
                result = (int32_t)size;
            }
            p_secret_value_unref(value);
        }
    }
    p_g_list_free_full(items, p_g_object_unref);
    return result;
}

int32_t nimbeam_keys(uint32_t op, const uint8_t *account, uint64_t n,
                  const uint8_t *secret, uint64_t len, uint8_t *out, uint64_t cap) {
    if (!account || !n || n > 256 || memchr(account, 0, n)) return -3;
    if (op > 2 || (!op && (!out || !cap))) return -4;
    if (op == 1 && (!secret || !len || len > 4096 || memchr(secret, 0, len))) return -4;
    pthread_once(&once, load);
    if (!loaded) return -5;
    char name[257] = {0};
    memcpy(name, account, n);
    void *schema = p_secret_schema_new("dev.nimbeam.app", 0, "account", 0, NULL);
    if (!schema) return -6;
    Error *error = NULL;
    void *attrs = p_secret_attributes_build(schema, "account", name, NULL);
    int32_t result = -6;
    if (attrs) {
        if (op == 1) {
            char password[4096];
            memcpy(password, secret, len);
            void *value = p_secret_value_new(password, (ptrdiff_t)len, "text/plain");
            explicit_bzero(password, sizeof password);
            if (value) {
                result = p_secret_service_store_sync(NULL, schema, attrs, "default", name, value, NULL, &error) ? 0 : -2;
                p_secret_value_unref(value);
            }
        } else {
            result = read_or_delete(schema, attrs, op == 2, out, cap, &error);
        }
        p_g_hash_table_unref(attrs);
    }
    if (error) {
        result = error->domain == p_secret_error_get_quark() && error->code == IS_LOCKED ? -2 : -6;
        p_g_error_free(error);
    }
    p_secret_schema_unref(schema);
    return result;
}
