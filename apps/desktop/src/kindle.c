// Private Linux helper. One bounded MTP session per request. Keep libmtp's
// diagnostics (which may include device identifiers) off the protocol pipe.
#include <glib.h>
#include <inttypes.h>
#include <libmtp.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

enum result {
    OK,
    ABSENT,
    MULTIPLE,
    BUSY,
    STORAGE,
    LIST,
    CHANGED,
    NAME_TAKEN,
    FULL,
    UNCERTAIN,
    INVALID_INPUT,
    SAME
};
static FILE *reply;

static char *key(const char *name) {
    if (!name || !g_utf8_validate(name, -1, NULL))
        return NULL;
    g_autofree char *fold = g_utf8_casefold(name, -1);
    return g_utf8_normalize(fold, -1, G_NORMALIZE_NFC);
}

struct entry {
    uint32_t id;
    uint64_t size;
    bool folder;
};

// Enumerate only the root and documents. An ambiguous listing is not an
// empty directory. Never overwrite, rename or delete an existing object.
static int lookup(LIBMTP_mtpdevice_t *dev, uint32_t parent, const char *name, struct entry *out) {
    g_autofree char *wanted = key(name);
    if (!wanted)
        return INVALID_INPUT;
    LIBMTP_Clear_Errorstack(dev);
    LIBMTP_file_t *f = LIBMTP_Get_Files_And_Folders(dev, dev->storage->id, parent);
    int status = OK;
    *out = (struct entry){0};
    while (f) {
        LIBMTP_file_t *next = f->next;
        g_autofree char *candidate = key(f->filename);
        if (!candidate)
            status = LIST;
        else if (!strcmp(wanted, candidate)) {
            if (out->id || !f->item_id)
                status = LIST;
            *out = (struct entry){f->item_id, f->filesize, f->filetype == LIBMTP_FILETYPE_FOLDER};
        }
        LIBMTP_destroy_file_t(f);
        f = next;
    }
    return LIBMTP_Get_Errorstack(dev) ? LIST : status;
}

struct compare {
    const unsigned char *data;
    size_t left;
    bool different;
};
static uint16_t compare_chunk(void *params, void *opaque, uint32_t len, unsigned char *data,
                              uint32_t *used) {
    (void)params;
    struct compare *c = opaque;
    if (len > c->left)
        return LIBMTP_HANDLER_RETURN_ERROR;
    if (memcmp(c->data, data, len))
        c->different = true;
    c->data += len;
    c->left -= len;
    *used = len;
    return LIBMTP_HANDLER_RETURN_OK;
}

static int transfer(LIBMTP_mtpdevice_t *dev, uint32_t docs, const char *token) {
    char expected[80], name[256], hash[80];
    if (!fgets(expected, sizeof expected, stdin) || !fgets(name, sizeof name, stdin) ||
        !fgets(hash, sizeof hash, stdin))
        return INVALID_INPUT;
    alarm(60);
    g_strchomp(expected);
    g_strchomp(name);
    g_strchomp(hash);
    if (strcmp(expected, token))
        return CHANGED;
    bool azw3 = g_str_has_suffix(name, ".azw3");
    if ((!azw3 && !g_str_has_suffix(name, ".txt")) || name[0] == '.' || strpbrk(name, "/\\:\r\n"))
        return INVALID_INPUT;
    const size_t limit = (azw3 ? 64 : 8) * 1024 * 1024;
    g_autofree unsigned char *data = g_malloc(limit + 1);
    size_t size = fread(data, 1, limit + 1, stdin);
    if (!size || size > limit || ferror(stdin) ||
        (azw3 ? (size < 78 || memcmp(data + 60, "BOOKMOBI", 8))
              : !g_utf8_validate((char *)data, size, NULL)))
        return INVALID_INPUT;
    g_autofree char *actual = g_compute_checksum_for_data(G_CHECKSUM_SHA256, data, size);
    if (strcmp(hash, actual))
        return INVALID_INPUT;
    struct entry target;
    int rc = lookup(dev, docs, name, &target);
    if (rc)
        return rc;
    bool existing = target.id != 0;
    if (existing && (target.folder || target.size != size))
        return NAME_TAKEN;
    if (!existing) {
        if (dev->storage->FreeSpaceInBytes < size + 1048576)
            return FULL;
        FILE *stage = tmpfile();
        if (!stage)
            return INVALID_INPUT;
        if (fwrite(data, 1, size, stage) != size || fflush(stage) || fseek(stage, 0, SEEK_SET)) {
            fclose(stage);
            return INVALID_INPUT;
        }
        LIBMTP_file_t *file = LIBMTP_new_file_t();
        if (!file) {
            fclose(stage);
            return INVALID_INPUT;
        }
        file->storage_id = dev->storage->id;
        file->parent_id = docs;
        file->filename = g_strdup(name);
        file->filetype = azw3 ? LIBMTP_FILETYPE_UNKNOWN : LIBMTP_FILETYPE_TEXT;
        file->filesize = size;
        // The tested Paperwhite rejects SetObjectPropValue (rename). Issue
        // one create, never a second upload to the same name after failure.
        int sent = LIBMTP_Send_File_From_File_Descriptor(dev, fileno(stage), file, NULL, NULL);
        uint32_t created = file->item_id;
        LIBMTP_destroy_file_t(file);
        fclose(stage);
        if (sent || !created || lookup(dev, docs, name, &target) || target.id != created ||
            target.folder || target.size != size)
            return UNCERTAIN;
    }
    struct compare c = {data, size, false};
    if (LIBMTP_Get_File_To_Handler(dev, target.id, compare_chunk, &c, NULL, NULL) || c.left)
        return UNCERTAIN;
    if (c.different)
        return existing ? NAME_TAKEN : UNCERTAIN;
    fprintf(reply, "%s\n", actual);
    return existing ? SAME : OK;
}

static int session(LIBMTP_mtpdevice_t *dev, uint32_t bus, uint8_t number, bool send) {
    if (LIBMTP_Get_Storage(dev, 0) < 0 || !dev->storage || dev->storage->next ||
        dev->storage->AccessCapability)
        return STORAGE;
    struct entry docs;
    if (lookup(dev, LIBMTP_FILES_AND_FOLDERS_ROOT, "documents", &docs) || !docs.id || !docs.folder)
        return LIST;
    // A reconnection requires a fresh review. No serial number is requested.
    char token[80];
    snprintf(token, sizeof token, "%u:%u:%u:%" PRIu64, bus, number, dev->storage->id,
             dev->storage->MaxCapacity);
    fprintf(reply, "%s %" PRIu64 "\n", token, dev->storage->FreeSpaceInBytes);
    if (!send)
        return OK;
    if (fflush(reply))
        return INVALID_INPUT;
    alarm(300);
    return transfer(dev, docs.id, token);
}

int main(int argc, char **argv) {
    if (argc != 2 || (strcmp(argv[1], "probe") && strcmp(argv[1], "session")))
        return INVALID_INPUT;
    reply = fdopen(dup(STDOUT_FILENO), "w");
    if (!reply || !freopen("/dev/null", "w", stdout))
        return INVALID_INPUT;
    alarm(60);
    LIBMTP_Init();
    LIBMTP_raw_device_t *raw = NULL, *chosen = NULL;
    int count = 0;
    LIBMTP_error_number_t rc = LIBMTP_Detect_Raw_Devices(&raw, &count);
    if (rc != LIBMTP_ERROR_NONE)
        return rc == LIBMTP_ERROR_NO_DEVICE_ATTACHED ? ABSENT : BUSY;
    for (int i = 0; i < count; i++) {
        if (raw[i].device_entry.vendor_id != 0x1949 || raw[i].device_entry.product_id != 0x9981)
            continue;
        if (chosen) {
            free(raw);
            return MULTIPLE;
        }
        chosen = &raw[i];
    }
    if (!chosen) {
        free(raw);
        return ABSENT;
    }
    // libmtp 1.1.23 assigns generic Android quirks to 1949:9981. Its
    // FORCE_RESET_ON_CLOSE bit (internal device-flags.h, upstream #473)
    // can kick a Paperwhite out of USB mode. Keep normal MTP teardown.
    const uint32_t reset_on_close = UINT32_C(0x10000000);
    chosen->device_entry.device_flags &= ~reset_on_close;
    LIBMTP_mtpdevice_t *dev = LIBMTP_Open_Raw_Device_Uncached(chosen);
    if (!dev) {
        free(raw);
        return BUSY;
    }
    int status = session(dev, chosen->bus_location, chosen->devnum, !strcmp(argv[1], "session"));
    LIBMTP_Release_Device(dev);
    free(raw);
    fclose(reply);
    return status;
}
