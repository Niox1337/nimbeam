#include <libproc.h>
#include <stdint.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

// The Keychain helper only answers a piped request from the same executable.
int32_t nimbeam_key_parent(void) {
    char parent[PROC_PIDPATHINFO_MAXSIZE], self[PROC_PIDPATHINFO_MAXSIZE];
    struct stat input, output;
    return !fstat(STDIN_FILENO, &input) && S_ISFIFO(input.st_mode)
        && !fstat(STDOUT_FILENO, &output) && S_ISFIFO(output.st_mode)
        && proc_pidpath(getppid(), parent, sizeof parent) > 0
        && proc_pidpath(getpid(), self, sizeof self) > 0 && !strcmp(parent, self);
}
