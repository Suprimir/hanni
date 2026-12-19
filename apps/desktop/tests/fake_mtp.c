// Test transport for the real helper. No USB enumeration or hardware access.
#include <errno.h>
#include <libmtp.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static LIBMTP_devicestorage_t storage = {
    .id = 3, .MaxCapacity = 99999999, .FreeSpaceInBytes = 9999999};
static LIBMTP_mtpdevice_t device = {.storage = &storage};
static char bytes[2 * 1024 * 1024];
static size_t size;
static const char *filename;
static int scenario(const char *s) { return getenv("SCENARIO") && !strcmp(getenv("SCENARIO"), s); }

// In persistent tests the process runs inside a disposable fake reader.
// Object IDs are session-local. Only fixture names may be created.
static uint32_t docs(void) { return getenv("RECONNECTED") ? 11 : 10; }
static const char *objects[] = {
    "Test.azw3", "Retry.azw3", "Other.azw3",  "Alpha.txt",
    "Beta.txt",  "Gamma.txt",  "Sample.azw3", "thumbnail_0123456789_EBOK_portrait.jpg"};
#define OBJECTS (sizeof objects / sizeof objects[0])

static LIBMTP_file_t *documents(int covers) {
    LIBMTP_file_t *head = NULL;
    for (size_t i = 0; i < OBJECTS; i++) {
        if ((i == OBJECTS - 1) != covers)
            continue;
        struct stat st;
        if (stat(objects[i], &st) < 0) {
            if (errno != ENOENT)
                abort();
            continue;
        }
        LIBMTP_file_t *f = LIBMTP_new_file_t();
        f->filename = strdup(objects[i]);
        f->item_id = scenario("changed-id") ? 200 + i : 100 + i;
        f->filesize = st.st_size;
        f->filetype = LIBMTP_FILETYPE_UNKNOWN;
        f->next = head;
        head = f;
    }
    return head;
}

char *LIBMTP_Get_Serialnumber(LIBMTP_mtpdevice_t *dev) {
    if (getenv("EMPTY_MTP_SERIAL"))
        return strdup("");
    if (!getenv("FAKE_READER") || scenario("no-serial"))
        return NULL;
    return strdup(scenario("other-reader") ? "reader-2" : "reader-1");
}
int LIBMTP_Delete_Object(LIBMTP_mtpdevice_t *dev, uint32_t id) {
    if (scenario("delete-failed"))
        return -1;
    if (!getenv("FAKE_READER") || (id != 100 && id != 103) ||
        (!scenario("normal") && !scenario("disconnect")))
        abort();
    return unlink(objects[id - 100]);
}
static int upload(MTPDataGetFunc get, void *ctx, LIBMTP_file_t *f) {
    size_t i = 0;
    while (i < OBJECTS && strcmp(objects[i], f->filename))
        i++;
    if (i >= OBJECTS || i == 2 || f->parent_id != (i == OBJECTS - 1 ? 31 : docs()) ||
        f->storage_id != 3)
        abort();
    FILE *out = fopen(objects[i], "wbx");
    if (!out)
        abort(); // An attempted overwrite is a test failure.
    f->item_id = 100 + i;
    int percent = getenv("CUT") ? atoi(getenv("CUT")) : 100;
    if (percent < 1 || percent > 100)
        abort();
    size_t left = f->filesize * percent / 100;
    while (left) {
        unsigned char chunk[16384];
        uint32_t n = 0;
        if (get(NULL, ctx, left < sizeof chunk ? left : sizeof chunk, chunk, &n) || !n ||
            fwrite(chunk, 1, n, out) != (size_t)n)
            abort();
        left -= n;
    }
    if (fflush(out) || fsync(fileno(out)))
        abort();
    if (scenario("kill"))
        raise(SIGKILL);
    if (fclose(out))
        abort();
    if (scenario("space")) {
        errno = ENOSPC;
        return -1;
    }
    return scenario("disconnect") ? -1 : 0;
}

static int download(uint32_t id, MTPDataPutFunc put, void *ctx) {
    if (id < 100 || id >= 100 + OBJECTS)
        abort();
    FILE *in = fopen(objects[id - 100], "rb");
    if (!in)
        abort();
    unsigned char chunk[16384];
    size_t len;
    while ((len = fread(chunk, 1, sizeof chunk, in))) {
        uint32_t used = 0;
        if (put(NULL, ctx, len, chunk, &used) || used != len || scenario("read-loss")) {
            fclose(in);
            return -1;
        }
    }
    int error = ferror(in);
    fclose(in);
    return error ? -1 : 0;
}

LIBMTP_error_number_t LIBMTP_Detect_Raw_Devices(LIBMTP_raw_device_t **raw, int *count) {
    *count = scenario("multiple") ? 2 : 1;
    *raw = calloc(*count, sizeof **raw);
    for (int i = 0; i < *count; i++) {
        (*raw)[i].device_entry.vendor_id = 0x1949;
        (*raw)[i].device_entry.product_id = 0x9981;
        (*raw)[i].device_entry.device_flags = scenario("fixed") ? 0x08008106 : 0x18008106;
        (*raw)[i].bus_location = 1;
        (*raw)[i].devnum = getenv("RECONNECTED") ? 3 : 2;
    }
    return LIBMTP_ERROR_NONE;
}
LIBMTP_mtpdevice_t *LIBMTP_Open_Raw_Device_Uncached(LIBMTP_raw_device_t *raw) {
    if (raw->device_entry.device_flags != 0x08008106)
        abort();
    if (scenario("kio"))
        return NULL;
    return &device;
}
void LIBMTP_Release_Device(LIBMTP_mtpdevice_t *dev) {}
int LIBMTP_Get_Storage(LIBMTP_mtpdevice_t *dev, int sort) {
    if (scenario("full"))
        storage.FreeSpaceInBytes = 1;
    if (scenario("locked"))
        storage.AccessCapability = 1;
    if (scenario("existing")) {
        filename = "VIAJE.TXT";
        memcpy(bytes, "abc", 3);
        size = 3;
    }
    return 0;
}
LIBMTP_file_t *LIBMTP_Get_Files_And_Folders(LIBMTP_mtpdevice_t *dev, uint32_t store,
                                            uint32_t parent) {
    int root = parent == LIBMTP_FILES_AND_FOLDERS_ROOT;
    if ((parent == docs() || parent == 31) && getenv("FAKE_READER"))
        return documents(parent == 31);
    if (!root && !filename && !(parent == 30 && getenv("FAKE_CACHE")))
        return NULL;
    LIBMTP_file_t *f = LIBMTP_new_file_t();
    f->item_id = root ? docs() : 20;
    f->filename = strdup(root ? "documents" : (filename ? filename : ""));
    f->filetype = root ? LIBMTP_FILETYPE_FOLDER : LIBMTP_FILETYPE_TEXT;
    f->filesize = size;
    if (root && (getenv("FAKE_CACHE") || scenario("cover") || scenario("cover-conflict"))) {
        f->next = LIBMTP_new_file_t();
        f->next->filename = strdup("system");
        f->next->item_id = 30;
        f->next->filetype = LIBMTP_FILETYPE_FOLDER;
    }
    if (parent == 30) {
        free(f->filename);
        f->filename = strdup("thumbnails");
        f->filetype = LIBMTP_FILETYPE_FOLDER;
        f->item_id = 31;
    }
    if (parent == 31 && scenario("cover-conflict")) {
        free(f->filename);
        f->filename = strdup("thumbnail_123456ABCD_EBOK_portrait.jpg");
    }
    return f;
}
int LIBMTP_Send_File_From_Handler(LIBMTP_mtpdevice_t *dev, MTPDataGetFunc get, void *ctx,
                                  LIBMTP_file_t *f, LIBMTP_progressfunc_t cb, const void *arg) {
    if (getenv("FAKE_READER"))
        return upload(get, ctx, f);
    if (f->parent_id == 31) {
        if (!scenario("cover") || f->filetype != LIBMTP_FILETYPE_JPEG ||
            strcmp(f->filename, "thumbnail_123456ABCD_EBOK_portrait.jpg"))
            abort();
    } else if (filename || f->parent_id != docs() || f->storage_id != 3 ||
               f->filesize > sizeof bytes)
        abort();
    f->item_id = 20;
    uint32_t got;
    if (get(NULL, ctx, sizeof bytes, (unsigned char *)bytes, &got))
        abort();
    size = got;
    filename = strdup(f->filename);
    f->item_id = 20;
    if (scenario("corrupt"))
        bytes[0] ^= 1;
    return scenario("disconnect") ? -1 : 0;
}
int LIBMTP_Get_File_To_Handler(LIBMTP_mtpdevice_t *dev, uint32_t id, MTPDataPutFunc put, void *ctx,
                               LIBMTP_progressfunc_t cb, const void *arg) {
    if (getenv("FAKE_READER"))
        return download(id, put, ctx);
    if (id != 20 || !size)
        abort();
    uint32_t used;
    if (put(NULL, ctx, 1, (unsigned char *)bytes, &used) || used != 1)
        return -1;
    if (scenario("short"))
        return 0;
    return put(NULL, ctx, size - 1, (unsigned char *)bytes + 1, &used);
}
