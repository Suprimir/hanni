// Test transport for the real helper. No USB enumeration or hardware access.
#include <libmtp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static LIBMTP_devicestorage_t storage = {
    .id = 3, .MaxCapacity = 99999999, .FreeSpaceInBytes = 9999999};
static LIBMTP_mtpdevice_t device = {.storage = &storage};
static char bytes[2 * 1024 * 1024];
static size_t size;
static const char *filename;
static int scenario(const char *s) { return getenv("SCENARIO") && !strcmp(getenv("SCENARIO"), s); }

LIBMTP_error_number_t LIBMTP_Detect_Raw_Devices(LIBMTP_raw_device_t **raw, int *count) {
    *count = scenario("multiple") ? 2 : 1;
    *raw = calloc(*count, sizeof **raw);
    for (int i = 0; i < *count; i++) {
        (*raw)[i].device_entry.vendor_id = 0x1949;
        (*raw)[i].device_entry.product_id = 0x9981;
        (*raw)[i].device_entry.device_flags = scenario("fixed") ? 0x08008106 : 0x18008106;
        (*raw)[i].bus_location = 1;
        (*raw)[i].devnum = 2;
    }
    return LIBMTP_ERROR_NONE;
}
LIBMTP_mtpdevice_t *LIBMTP_Open_Raw_Device_Uncached(LIBMTP_raw_device_t *raw) {
    if (raw->device_entry.device_flags != 0x08008106)
        abort();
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
    if (!root && !filename)
        return NULL;
    LIBMTP_file_t *f = LIBMTP_new_file_t();
    f->item_id = root ? 10 : 20;
    f->filename = strdup(root ? "documents" : filename);
    f->filetype = root ? LIBMTP_FILETYPE_FOLDER : LIBMTP_FILETYPE_TEXT;
    f->filesize = size;
    if (root && (scenario("cover") || scenario("cover-conflict"))) {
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
int LIBMTP_Send_File_From_File_Descriptor(LIBMTP_mtpdevice_t *dev, int fd, LIBMTP_file_t *f,
                                          LIBMTP_progressfunc_t cb, const void *arg) {
    if (f->parent_id == 31) {
        if (!scenario("cover") || f->filetype != LIBMTP_FILETYPE_JPEG ||
            strcmp(f->filename, "thumbnail_123456ABCD_EBOK_portrait.jpg"))
            abort();
    } else if (filename || f->parent_id != 10 || f->storage_id != 3 || f->filesize > sizeof bytes)
        abort();
    size = read(fd, bytes, sizeof bytes);
    filename = strdup(f->filename);
    f->item_id = 20;
    if (scenario("corrupt"))
        bytes[0] ^= 1;
    return scenario("disconnect") ? -1 : 0;
}
int LIBMTP_Get_File_To_Handler(LIBMTP_mtpdevice_t *dev, uint32_t id, MTPDataPutFunc put, void *ctx,
                               LIBMTP_progressfunc_t cb, const void *arg) {
    if (id != 20 || !size)
        abort();
    uint32_t used;
    if (put(NULL, ctx, 1, (unsigned char *)bytes, &used) || used != 1)
        return -1;
    if (scenario("short"))
        return 0;
    return put(NULL, ctx, size - 1, (unsigned char *)bytes + 1, &used);
}
