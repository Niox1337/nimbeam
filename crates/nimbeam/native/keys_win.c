#include <windows.h>
#include <wincred.h>
#include <stdint.h>
#include <string.h>

int32_t nimbeam_clear_deepseek(void) {
    return SetEnvironmentVariableW(L"DEEPSEEK_API_KEY", NULL) || GetLastError() == ERROR_ENVVAR_NOT_FOUND ? 0 : -1;
}

static int32_t failure(void) {
    DWORD error = GetLastError();
    if (error == ERROR_NOT_FOUND) return -1;
    return error == ERROR_ACCESS_DENIED ? -2 : -6;
}

int32_t nimbeam_keys(uint32_t op, const uint8_t *account, uint64_t n,
                  const uint8_t *secret, uint64_t len, uint8_t *out, uint64_t cap) {
    if (!account || !n || n > 256 || memchr(account, 0, n)) return -3;
    WCHAR name[257], target[280] = L"dev.nimbeam.app/";
    int count = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)account, (int)n, name, 256);
    if (!count) return -3;
    name[count] = 0;
    memcpy(target + (sizeof(L"dev.nimbeam.app/") / sizeof(WCHAR) - 1), name, (count + 1) * sizeof(WCHAR));
    if (op == 2) return CredDeleteW(target, CRED_TYPE_GENERIC, 0) ? 0 : failure();
    if (op == 1) {
        if (!secret || !len || len > CRED_MAX_CREDENTIAL_BLOB_SIZE) return -4;
        CREDENTIALW entry = {0};
        entry.Type = CRED_TYPE_GENERIC;
        entry.TargetName = target;
        entry.UserName = name;
        entry.Persist = CRED_PERSIST_LOCAL_MACHINE;
        entry.CredentialBlobSize = (DWORD)len;
        entry.CredentialBlob = (LPBYTE)secret;
        return CredWriteW(&entry, 0) ? 0 : failure();
    }
    if (op != 0 || !out || !cap) return -4;
    PCREDENTIALW entry = NULL;
    if (!CredReadW(target, CRED_TYPE_GENERIC, 0, &entry)) return failure();
    DWORD size = entry->CredentialBlobSize;
    int32_t result = -4;
    if (entry->CredentialBlob) {
        if (size && size <= cap && size <= CRED_MAX_CREDENTIAL_BLOB_SIZE) {
            memcpy(out, entry->CredentialBlob, size);
            result = (int32_t)size;
        }
        SecureZeroMemory(entry->CredentialBlob, size);
    }
    CredFree(entry);
    return result;
}
