// Private Linux helper. One bounded MTP session per request. Keep libmtp's
// diagnostics (which may include device identifiers) off the protocol pipe.
#include "kindle_kio.h"
#include <errno.h>
#include <glib.h>
#include <inttypes.h>
#include <libmtp.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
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

struct reader {
    LIBMTP_mtpdevice_t *native;
    Kio *kio;
    LIBMTP_devicestorage_t *storage;
};

static LIBMTP_file_t *list_files(struct reader *dev, uint32_t parent, gboolean *failed) {
    if (dev->kio)
        return kio_list(dev->kio, parent, failed);
    LIBMTP_Clear_Errorstack(dev->native);
    LIBMTP_file_t *files = LIBMTP_Get_Files_And_Folders(dev->native, dev->storage->id, parent);
    *failed = LIBMTP_Get_Errorstack(dev->native) != NULL;
    return files;
}

static int read_file(struct reader *dev, uint32_t id, uint64_t size, MTPDataPutFunc put, void *ctx) {
    if (dev->kio)
        return kio_read(dev->kio, id, size, put, ctx);
    return LIBMTP_Get_File_To_Handler(dev->native, id, put, ctx, NULL, NULL);
}

static char *key(const char *name) {
    if (!name || !g_utf8_validate(name, -1, NULL))
        return NULL;
    g_autofree char *fold = g_utf8_casefold(name, -1);
    return g_utf8_normalize(fold, -1, G_NORMALIZE_NFC);
}

struct entry {
    uint32_t id;
    uint64_t size;
    bool folder, exact;
};

// Enumerate only the requested directory. An ambiguous listing is not an
// empty directory.
static int lookup(struct reader *dev, uint32_t parent, const char *name, struct entry *out) {
    g_autofree char *wanted = key(name);
    if (!wanted)
        return INVALID_INPUT;
    gboolean failed;
    LIBMTP_file_t *f = list_files(dev, parent, &failed);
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
            *out = (struct entry){f->item_id, f->filesize, f->filetype == LIBMTP_FILETYPE_FOLDER,
                                  !strcmp(name, f->filename)};
        }
        LIBMTP_destroy_file_t(f);
        f = next;
    }
    return failed ? LIST : status;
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

// Some Paperwhites return an empty MTP serial. Match Linux's USB device
// by the selected bus and address, never by model or port alone.
static char *usb_serial(uint32_t bus, uint8_t number) {
#ifndef HANNI_USB_ROOT
#define HANNI_USB_ROOT "/sys/bus/usb/devices"
#endif
    const char *root = HANNI_USB_ROOT;
    g_autoptr(GDir) dir = g_dir_open(root, 0, NULL);
    if (!dir)
        return NULL;
    g_autofree char *address = g_strdup_printf("\nDEVNAME=bus/usb/%03u/%03u\n", bus, number);
    const char *entry;
    while ((entry = g_dir_read_name(dir))) {
        if (strchr(entry, ':'))
            continue;
        g_autofree char *path = g_build_filename(root, entry, "uevent", NULL);
        g_autofree char *info = NULL;
        if (!g_file_get_contents(path, &info, NULL, NULL))
            continue;
        if (!strstr(info, address) || !strstr(info, "\nPRODUCT=1949/9981/"))
            continue;
        g_autofree char *serial_path = g_build_filename(root, entry, "serial", NULL);
        char *serial = NULL;
        if (g_file_get_contents(serial_path, &serial, NULL, NULL))
            return g_strstrip(serial);
    }
    return NULL;
}

// A handle alone is not a persistent identity. Require the same reader,
// destination, source, recent create receipt and a complete prefix readback.
static char *journal_path(struct reader *dev, const char *name, const char *serial) {
    if (!serial || strlen(serial) < 6 || strspn(serial, "0 ") == strlen(serial))
        return NULL;
    // The documents folder handle changes on USB reconnect. Only books are journaled.
    g_autofree char *identity =
        g_strdup_printf("v2:%zu:%s:%u:%" PRIu64 ":documents/%s", strlen(serial), serial,
                        dev->storage->id, dev->storage->MaxCapacity, name);
    g_autofree char *key = g_compute_checksum_for_string(G_CHECKSUM_SHA256, identity, -1);
    g_autofree char *dir = g_build_filename(g_get_user_state_dir(), "hanni", "mtp", NULL);
    if (g_mkdir_with_parents(dir, 0700))
        return NULL;
    return g_build_filename(dir, key, NULL);
}

struct upload {
    LIBMTP_file_t *file;
    const unsigned char *data;
    size_t offset;
    const char *path;
    const char *digest;
};

static uint16_t supply(void *params, void *ctx, uint32_t requested, unsigned char *out,
                       uint32_t *used) {
    (void)params;
    struct upload *u = ctx;
    // libmtp assigns the new handle before requesting the first payload byte.
    if (!u->offset && u->path && u->file->item_id && u->file->item_id != UINT32_MAX) {
        g_autofree char *record = g_strdup_printf("%u:%s", u->file->item_id, u->digest);
        // If state is unavailable the upload can still succeed, but a partial
        // will be treated as a conflict on retry.
        g_file_set_contents_full(u->path, record, -1,
                                 G_FILE_SET_CONTENTS_CONSISTENT | G_FILE_SET_CONTENTS_DURABLE, 0600,
                                 NULL);
    }
    *used = MIN(requested, u->file->filesize - u->offset);
    memcpy(out, u->data + u->offset, *used);
    u->offset += *used;
    return LIBMTP_HANDLER_RETURN_OK;
}

static int clear_partial(struct reader *dev, uint32_t parent, const char *name,
                         struct entry target, const unsigned char *data, size_t size,
                         const char *path, const char *digest) {
    if (!dev->native || !path || !target.exact || target.id == UINT32_MAX || !target.size || target.size >= size)
        return NAME_TAKEN;
    g_autofree char *expected = g_strdup_printf("%u:%s", target.id, digest);
    g_autofree char *record = NULL;
    struct stat st;
    time_t now = time(NULL);
    gsize length;
    if (lstat(path, &st) || !S_ISREG(st.st_mode) || st.st_uid != geteuid() ||
        st.st_size != (off_t)strlen(expected) || st.st_mtime > now || now - st.st_mtime > 86400 ||
        !g_file_get_contents(path, &record, &length, NULL) || length != strlen(expected) ||
        memcmp(record, expected, length))
        return NAME_TAKEN;
    if (dev->storage->FreeSpaceInBytes < size + 1048576)
        return FULL;
    struct compare c = {data, target.size, false};
    if (read_file(dev, target.id, target.size, compare_chunk, &c) || c.left)
        return UNCERTAIN;
    if (c.different)
        return NAME_TAKEN;
    struct entry current;
    if (lookup(dev, parent, name, &current) || current.id != target.id || current.folder ||
        !current.exact || current.size != target.size)
        return CHANGED;
    if (LIBMTP_Delete_Object(dev->native, target.id) || lookup(dev, parent, name, &current) || current.id)
        return UNCERTAIN;
    return OK;
}

static int put_verified(struct reader *dev, uint32_t parent, const char *name,
                        const unsigned char *data, size_t size, LIBMTP_filetype_t type,
                        const char *digest, const char *serial) {
    struct entry target;
    int rc = lookup(dev, parent, name, &target);
    if (rc)
        return rc;
    g_autofree char *path = digest ? journal_path(dev, name, serial) : NULL;
    bool existing = target.id != 0;
    if (existing && target.folder)
        return NAME_TAKEN;
    if (existing && target.size != size) {
        rc = clear_partial(dev, parent, name, target, data, size, path, digest);
        if (rc)
            return rc;
        existing = false;
    }
    if (!existing) {
        if (dev->storage->FreeSpaceInBytes < size + 1048576)
            return FULL;
        if (path && unlink(path) && errno != ENOENT)
            return INVALID_INPUT;
        LIBMTP_file_t *file = LIBMTP_new_file_t();
        if (!file)
            return INVALID_INPUT;
        file->storage_id = dev->storage->id;
        file->parent_id = parent;
        file->filename = g_strdup(name);
        file->filetype = type;
        file->filesize = size;
        // The tested Paperwhite rejects SetObjectPropValue (rename). Issue
        // one create, never a second upload to the same name after failure.
        struct upload u = {file, data, 0, path, digest};
        int sent = dev->kio ? kio_send(dev->kio, file, data)
                            : LIBMTP_Send_File_From_Handler(dev->native, supply, &u, file, NULL, NULL);
        uint32_t created = file->item_id;
        LIBMTP_destroy_file_t(file);
        if (sent || !created || lookup(dev, parent, name, &target) || target.id != created ||
            target.folder || target.size != size)
            return UNCERTAIN;
    }
    struct compare c = {data, size, false};
    if (read_file(dev, target.id, target.size, compare_chunk, &c) || c.left)
        return UNCERTAIN;
    if (c.different)
        return existing ? NAME_TAKEN : UNCERTAIN;
    if (path)
        unlink(path);
    return existing ? SAME : OK;
}

static int transfer(struct reader *dev, uint32_t docs, const char *token, uint32_t bus,
                    uint8_t number) {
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
    // Optional JPEG precedes the book. Accept only a fixed-size identifier,
    // never a caller-supplied cache path.
    char key_id[11] = {0};
    unsigned int jpeg_size = 0;
    g_autofree unsigned char *jpeg = NULL;
    if (g_str_has_prefix(hash, "cover ")) {
        char extra;
        if (!azw3 || sscanf(hash, "cover %10[0-9A-F] %u%c", key_id, &jpeg_size, &extra) != 2 ||
            strlen(key_id) != 10 || jpeg_size < 4 || jpeg_size > 1048576 ||
            !fgets(hash, sizeof hash, stdin))
            return INVALID_INPUT;
        g_strchomp(hash);
        jpeg = g_malloc(jpeg_size);
        if (fread(jpeg, 1, jpeg_size, stdin) != jpeg_size || jpeg[0] != 0xff || jpeg[1] != 0xd8 ||
            jpeg[jpeg_size - 2] != 0xff || jpeg[jpeg_size - 1] != 0xd9)
            return INVALID_INPUT;
    }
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
    // KMTPd has no early create receipt: never journal or replace a partial via KIO.
    g_autofree char *serial = dev->native ? LIBMTP_Get_Serialnumber(dev->native) : NULL;
    if (dev->native && (!serial || !*serial)) {
        g_free(serial);
        serial = usb_serial(bus, number);
    }
    int result =
        put_verified(dev, docs, name, data, size,
                     azw3 ? LIBMTP_FILETYPE_UNKNOWN : LIBMTP_FILETYPE_TEXT, actual, serial);
    if (result != OK && result != SAME)
        return result;
    fprintf(reply, "%s\n", actual);
    if (jpeg) {
        struct entry system_dir, cache;
        char filename[64];
        snprintf(filename, sizeof filename, "thumbnail_%s_EBOK_portrait.jpg", key_id);
        if (!lookup(dev, LIBMTP_FILES_AND_FOLDERS_ROOT, "system", &system_dir) &&
            system_dir.folder && !lookup(dev, system_dir.id, "thumbnails", &cache) &&
            cache.folder) {
            int status = put_verified(dev, cache.id, filename, jpeg, jpeg_size,
                                      LIBMTP_FILETYPE_JPEG, NULL, NULL);
            if (status == OK || status == SAME) {
                g_autofree char *digest =
                    g_compute_checksum_for_data(G_CHECKSUM_SHA256, jpeg, jpeg_size);
                fprintf(reply, "%s\n", digest);
            }
        }
    }
    return result;
}

// Only regular, representable top-level documents participate. A name is
// never interpreted as a path. Keep protocol lines unambiguous.
static bool document_name(const char *name) {
    if (!name || !*name || name[0] == '.' || strlen(name) > 240 ||
        !g_utf8_validate(name, -1, NULL) || strpbrk(name, "/\\:") ||
        g_ascii_isspace(name[strlen(name) - 1]))
        return false;
    for (const char *p = name; *p; p = g_utf8_next_char(p)) {
        gunichar c = g_utf8_get_char(p);
        if (g_unichar_iscntrl(c) || g_unichar_type(c) == G_UNICODE_FORMAT || c == 0x2028 ||
            c == 0x2029)
            return false;
    }
    const char *ext = strrchr(name, '.');
    return ext && (!g_ascii_strcasecmp(ext, ".txt") || !g_ascii_strcasecmp(ext, ".azw3"));
}

struct fingerprint {
    GChecksum *sum;
    uint64_t left;
};
static uint16_t hash_chunk(void *params, void *opaque, uint32_t len, unsigned char *data,
                           uint32_t *used) {
    (void)params;
    struct fingerprint *fp = opaque;
    if (len > fp->left)
        return LIBMTP_HANDLER_RETURN_ERROR;
    g_checksum_update(fp->sum, data, len);
    fp->left -= len;
    *used = len;
    return LIBMTP_HANDLER_RETURN_OK;
}
static char *fingerprint(struct reader *dev, uint32_t id, uint64_t size) {
    if (!size || size > 64 * 1024 * 1024 || !id || id == UINT32_MAX)
        return NULL;
    g_autoptr(GChecksum) sum = g_checksum_new(G_CHECKSUM_SHA256);
    struct fingerprint fp = {sum, size};
    if (read_file(dev, id, size, hash_chunk, &fp) || fp.left)
        return NULL;
    return g_strdup(g_checksum_get_string(sum));
}

static int inventory(struct reader *dev, uint32_t docs, bool verify) {
    gboolean failed;
    LIBMTP_file_t *f = list_files(dev, docs, &failed);
    int result = failed ? LIST : OK;
    size_t count = 0;
    while (f) {
        LIBMTP_file_t *next = f->next;
        if (result == OK && f->filetype != LIBMTP_FILETYPE_FOLDER && document_name(f->filename)) {
            if (++count > 20000 || !f->item_id || f->item_id == UINT32_MAX)
                result = LIST;
            else {
                g_autofree char *digest = NULL;
                if (verify && f->filesize && f->filesize <= 64 * 1024 * 1024) {
                    alarm(60);
                    digest = fingerprint(dev, f->item_id, f->filesize);
                    if (!digest)
                        result = UNCERTAIN;
                }
                fprintf(reply, "%u\t%" PRIu64 "\t%s\t%s\n", f->item_id, f->filesize,
                        digest ? digest : "-", f->filename);
            }
        }
        LIBMTP_destroy_file_t(f);
        f = next;
    }
    return result;
}

// One confirmed document per request. Never trust a handle from an earlier
// session alone, and never follow a name into another directory.
static int remove_copy(struct reader *dev, uint32_t docs, const char *token) {
    char expected[80], name[256], hash[80], handle[32];
    if (!fgets(expected, sizeof expected, stdin) || !fgets(handle, sizeof handle, stdin) ||
        !fgets(hash, sizeof hash, stdin) || !fgets(name, sizeof name, stdin))
        return INVALID_INPUT;
    g_strchomp(expected);
    g_strchomp(handle);
    g_strchomp(hash);
    g_strchomp(name);
    guint64 id;
    if (strcmp(expected, token) || !document_name(name) || strlen(hash) != 64 ||
        !g_ascii_string_to_unsigned(handle, 10, 1, UINT32_MAX - 1, &id, NULL))
        return CHANGED;
    struct entry target, current;
    if (lookup(dev, docs, name, &target) || target.folder || !target.exact || target.id != id)
        return CHANGED;
    g_autofree char *actual = fingerprint(dev, target.id, target.size);
    if (!actual || strcmp(actual, hash))
        return CHANGED;
    if (lookup(dev, docs, name, &current) || current.folder || !current.exact || current.id != id ||
        current.size != target.size)
        return CHANGED;
    int removed = dev->kio ? kio_delete(dev->kio, target.id)
                           : LIBMTP_Delete_Object(dev->native, target.id);
    if (removed || lookup(dev, docs, name, &current) || current.id)
        return UNCERTAIN;
    fprintf(reply, "%s\n", actual);
    return OK;
}

static int session(struct reader *dev, uint32_t bus, uint8_t number, const char *command) {
    struct entry docs;
    if (lookup(dev, LIBMTP_FILES_AND_FOLDERS_ROOT, "documents", &docs) || !docs.id || !docs.folder)
        return LIST;
    // A reconnection requires a fresh review.
    char token[80];
    snprintf(token, sizeof token, "%u:%u:%u:%" PRIu64, bus, number, dev->storage->id,
             dev->storage->MaxCapacity);
    fprintf(reply, "%s %" PRIu64 "\n", token, dev->storage->FreeSpaceInBytes);
    if (!strcmp(command, "list") || !strcmp(command, "verify"))
        return inventory(dev, docs.id, !strcmp(command, "verify"));
    if (!strcmp(command, "remove"))
        return remove_copy(dev, docs.id, token);
    if (strcmp(command, "session"))
        return OK;
    if (fflush(reply))
        return INVALID_INPUT;
    alarm(300);
    return transfer(dev, docs.id, token, bus, number);
}

int main(int argc, char **argv) {
    if (argc != 2 ||
        (strcmp(argv[1], "probe") && strcmp(argv[1], "session") && strcmp(argv[1], "list") &&
         strcmp(argv[1], "verify") && strcmp(argv[1], "remove")))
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
    struct reader reader = {.native = LIBMTP_Open_Raw_Device_Uncached(chosen)};
    LIBMTP_devicestorage_t storage = {0};
    int status = BUSY;
    if (reader.native) {
        if (LIBMTP_Get_Storage(reader.native, 0) < 0 || !reader.native->storage ||
            reader.native->storage->next || reader.native->storage->AccessCapability) {
            status = STORAGE;
        } else {
            reader.storage = reader.native->storage;
            status = session(&reader, chosen->bus_location, chosen->devnum, argv[1]);
        }
        LIBMTP_Release_Device(reader.native);
    } else {
        reader.kio = kio_open(chosen->bus_location, chosen->devnum, &storage);
        if (reader.kio) {
            reader.storage = &storage;
            status = session(&reader, chosen->bus_location, chosen->devnum, argv[1]);
            kio_close(reader.kio);
        }
    }
    free(raw);
    fclose(reply);
    return status;
}
