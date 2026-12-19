// KMTPd owns the USB interface while Dolphin browses mtp:/. Use its existing
// connection without activating the daemon, unloading KIO or resetting USB.
#define _GNU_SOURCE
#include "kindle_kio.h"
#include <gio/gio.h>
#include <gio/gunixfdlist.h>
#include <sys/mman.h>
#include <unistd.h>
#include <fcntl.h>

#ifndef HANNI_SYS_ROOT
#define HANNI_SYS_ROOT ""
#endif

#define DEVICE "org.kde.kmtp.Device"
#define STORAGE "org.kde.kmtp.Storage"
#define FILE_FIELDS "(uuustxs)"

struct Kio {
    GDBusConnection *bus;
    char *owner, *storage, *uevent, *address;
    uint32_t store_id;
    GHashTable *paths;
};

void kio_close(Kio *k) {
    if (!k)
        return;
    g_clear_object(&k->bus);
    g_free(k->owner);
    g_free(k->storage);
    g_free(k->uevent);
    g_free(k->address);
    g_clear_pointer(&k->paths, g_hash_table_unref);
    g_free(k);
}
G_DEFINE_AUTOPTR_CLEANUP_FUNC(Kio, kio_close)

static gboolean connected(Kio *k) {
    g_autofree char *info = NULL;
    return g_file_get_contents(k->uevent, &info, NULL, NULL) && strstr(info, k->address) &&
           strstr(info, "\nPRODUCT=1949/9981/");
}

static GVariant *call(Kio *k, const char *path, const char *iface, const char *method,
                      GVariant *args, const char *type) {
    return g_dbus_connection_call_sync(k->bus, k->owner, path, iface, method, args,
                                       G_VARIANT_TYPE(type), G_DBUS_CALL_FLAGS_NO_AUTO_START, 12000,
                                       NULL, NULL);
}

static GVariant *property(Kio *k, const char *path, const char *iface, const char *name,
                          const GVariantType *type) {
    g_autoptr(GVariant) reply = call(k, path, "org.freedesktop.DBus.Properties", "Get",
                                     g_variant_new("(ss)", iface, name), "(v)");
    if (!reply)
        return NULL;
    g_autoptr(GVariant) value = NULL;
    g_variant_get(reply, "(v)", &value);
    return g_variant_is_of_type(value, type) ? g_steal_pointer(&value) : NULL;
}

Kio *kio_open(uint32_t bus, uint8_t number, LIBMTP_devicestorage_t *storage) {
    g_autoptr(Kio) k = g_new0(Kio, 1);
    k->bus = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, NULL);
    if (!k->bus)
        return NULL;
    // Pin the unique D-Bus owner so a daemon restart cannot redirect a write.
    g_autoptr(GVariant) owner = g_dbus_connection_call_sync(
        k->bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        "GetNameOwner", g_variant_new("(s)", "org.kde.kmtpd5"), G_VARIANT_TYPE("(s)"),
        G_DBUS_CALL_FLAGS_NO_AUTO_START, 3000, NULL, NULL);
    if (!owner)
        return NULL;
    g_variant_get(owner, "(s)", &k->owner);
    g_autoptr(GVariant) devices =
        call(k, "/modules/kmtpd", "org.kde.kmtp.Daemon", "listDevices", NULL, "(ao)");
    if (!devices)
        return NULL;
    k->address = g_strdup_printf("\nDEVNAME=bus/usb/%03u/%03u\n", bus, number);
    g_autoptr(GVariant) paths = g_variant_get_child_value(devices, 0);
    GVariantIter iter;
    const char *path;
    g_variant_iter_init(&iter, paths);
    while (g_variant_iter_next(&iter, "&o", &path)) {
        g_autoptr(GVariant) udi = property(k, path, DEVICE, "udi", G_VARIANT_TYPE_STRING);
        const char *prefix = "/org/kde/solid/udev";
        const char *id = udi ? g_variant_get_string(udi, NULL) : "";
        if (!g_str_has_prefix(id, "/org/kde/solid/udev/sys/devices/") || strstr(id, "/../"))
            continue;
        g_free(k->uevent);
        k->uevent = g_strconcat(HANNI_SYS_ROOT, id + strlen(prefix), "/uevent", NULL);
        if (!connected(k))
            continue;
        g_autoptr(GVariant) stores = call(k, path, DEVICE, "listStorages", NULL, "(ao)");
        if (!stores)
            return NULL;
        g_autoptr(GVariant) list = g_variant_get_child_value(stores, 0);
        if (g_variant_n_children(list) != 1)
            return NULL;
        g_variant_get_child(list, 0, "o", &k->storage);
        break;
    }
    if (!k->storage)
        return NULL;
    g_autoptr(GVariant) total =
        property(k, k->storage, STORAGE, "maxCapacity", G_VARIANT_TYPE_UINT64);
    g_autoptr(GVariant) avail =
        property(k, k->storage, STORAGE, "freeSpaceInBytes", G_VARIANT_TYPE_UINT64);
    g_autoptr(GVariant) docs = call(k, k->storage, STORAGE, "getFileMetadata",
                                    g_variant_new("(s)", "/documents"), "(" FILE_FIELDS ")");
    if (!total || !avail || !docs)
        return NULL;
    guint32 handle, parent;
    const char *name, *mime;
    g_variant_get(docs, "((uuu&stx&s))", &handle, &parent, &k->store_id, &name, NULL, NULL, &mime);
    if (!handle || !k->store_id || strcmp(name, "documents") || strcmp(mime, "inode/directory"))
        return NULL;
    storage->id = k->store_id;
    storage->MaxCapacity = g_variant_get_uint64(total);
    storage->FreeSpaceInBytes = g_variant_get_uint64(avail);
    k->paths = g_hash_table_new_full(g_direct_hash, g_direct_equal, NULL, g_free);
    return g_steal_pointer(&k);
}

LIBMTP_file_t *kio_list(Kio *k, uint32_t parent, gboolean *failed) {
    gboolean root = parent == LIBMTP_FILES_AND_FOLDERS_ROOT;
    const char *dir = root ? "/" : g_hash_table_lookup(k->paths, GUINT_TO_POINTER(parent));
    *failed = TRUE;
    if (!dir || !connected(k))
        return NULL;
    g_autoptr(GVariant) reply = call(k, k->storage, STORAGE, "getFilesAndFolders",
                                     g_variant_new("(s)", dir), "(a" FILE_FIELDS "i)");
    if (!reply)
        return NULL;
    gint result;
    g_variant_get_child(reply, 1, "i", &result);
    if (result)
        return NULL;
    g_autoptr(GVariant) files = g_variant_get_child_value(reply, 0);
    GVariantIter iter;
    guint32 id, folder, storage;
    guint64 size;
    const char *name, *mime;
    LIBMTP_file_t *head = NULL;
    g_variant_iter_init(&iter, files);
    while (g_variant_iter_next(&iter, "(uuu&stx&s)", &id, &folder, &storage, &name, &size, NULL,
                               &mime)) {
        if (!id || id == UINT32_MAX || storage != k->store_id || (!root && folder != parent) ||
            !*name || strchr(name, '/') || !strcmp(name, ".") || !strcmp(name, ".."))
            goto error;
        g_autofree char *path = g_build_filename(dir, name, NULL);
        const char *old = g_hash_table_lookup(k->paths, GUINT_TO_POINTER(id));
        if (old && strcmp(old, path))
            goto error;
        if (!old)
            g_hash_table_insert(k->paths, GUINT_TO_POINTER(id), g_steal_pointer(&path));
        LIBMTP_file_t *f = LIBMTP_new_file_t();
        if (!f)
            goto error;
        f->filename = g_strdup(name);
        f->item_id = id;
        f->filesize = size;
        f->filetype =
            !strcmp(mime, "inode/directory") ? LIBMTP_FILETYPE_FOLDER : LIBMTP_FILETYPE_UNKNOWN;
        f->next = head;
        head = f;
    }
    *failed = FALSE;
    return head;
error:
    while (head) {
        LIBMTP_file_t *next = head->next;
        LIBMTP_destroy_file_t(head);
        head = next;
    }
    return NULL;
}

static const char *checked_path(Kio *k, uint32_t id) {
    const char *path = g_hash_table_lookup(k->paths, GUINT_TO_POINTER(id));
    if (!path || !connected(k))
        return NULL;
    g_autoptr(GVariant) meta = call(k, k->storage, STORAGE, "getFileMetadata",
                                    g_variant_new("(s)", path), "(" FILE_FIELDS ")");
    if (!meta)
        return NULL;
    guint32 found, store;
    const char *name, *type;
    g_variant_get(meta, "((uuu&stx&s))", &found, NULL, &store, &name, NULL, NULL, &type);
    return found == id && store == k->store_id && !strcmp(strrchr(path, '/') + 1, name) &&
                   strcmp(type, "inode/directory")
               ? path
               : NULL;
}

int kio_delete(Kio *k, uint32_t id) {
    const char *path = checked_path(k, id);
    if (!path || !g_str_has_prefix(path, "/documents/") ||
        strchr(path + strlen("/documents/"), '/'))
        return -1;
    g_autoptr(GVariant) reply =
        call(k, k->storage, STORAGE, "deleteObject", g_variant_new("(s)", path), "(i)");
    gint result = -1;
    if (reply)
        g_variant_get(reply, "(i)", &result);
    return result;
}

// KMTPd replies when a transfer is queued. Completion is a separate signal;
// never report success without the caller's independent byte-for-byte check.
static void finished(GDBusConnection *bus, const char *sender, const char *path, const char *iface,
                     const char *signal, GVariant *args, gpointer data) {
    (void)bus;
    (void)sender;
    (void)path;
    (void)iface;
    (void)signal;
    int *status = data;
    if (g_variant_is_of_type(args, G_VARIANT_TYPE("(i)")))
        g_variant_get(args, "(i)", status);
}

static gboolean copy_fd(Kio *k, const char *method, const char *path, int fd) {
    g_autoptr(GUnixFDList) fds = g_unix_fd_list_new();
    if (!connected(k) || g_unix_fd_list_append(fds, fd, NULL) != 0)
        return FALSE;
    int status = G_MININT;
    guint sub =
        g_dbus_connection_signal_subscribe(k->bus, k->owner, STORAGE, "copyFinished", k->storage,
                                           NULL, G_DBUS_SIGNAL_FLAGS_NONE, finished, &status, NULL);
    g_autoptr(GVariant) reply = g_dbus_connection_call_with_unix_fd_list_sync(
        k->bus, k->owner, k->storage, STORAGE, method, g_variant_new("(hs)", 0, path),
        G_VARIANT_TYPE("(i)"), G_DBUS_CALL_FLAGS_NO_AUTO_START, 12000, fds, NULL, NULL, NULL);
    int queued = -1;
    if (reply)
        g_variant_get(reply, "(i)", &queued);
    // The helper's per-operation alarm also bounds the signal wait.
    while (queued == 0 && status == G_MININT)
        g_main_context_iteration(NULL, TRUE);
    g_dbus_connection_signal_unsubscribe(k->bus, sub);
    return !queued && !status && connected(k);
}

int kio_read(Kio *k, uint32_t id, uint64_t size, MTPDataPutFunc put, void *ctx) {
    const char *path = checked_path(k, id);
    if (!path || !size || size > 64 * 1024 * 1024)
        return -1;
    int fd = memfd_create("hanni-read", MFD_CLOEXEC | MFD_ALLOW_SEALING);
    if (fd < 0)
        return -1;
    int rc = -1;
    if (ftruncate(fd, size) || fcntl(fd, F_ADD_SEALS, F_SEAL_GROW | F_SEAL_SHRINK) ||
        !copy_fd(k, "getFileToFileDescriptor", path, fd) || lseek(fd, 0, SEEK_CUR) != (off_t)size ||
        fcntl(fd, F_ADD_SEALS, F_SEAL_WRITE) || lseek(fd, 0, SEEK_SET))
        goto done;
    unsigned char buf[65536];
    while (size) {
        ssize_t n = read(fd, buf, MIN(size, sizeof buf));
        uint32_t used = 0;
        if (n <= 0 || put(NULL, ctx, n, buf, &used) != LIBMTP_HANDLER_RETURN_OK ||
            used != (uint32_t)n)
            goto done;
        size -= n;
    }
    rc = 0;
done:
    close(fd);
    return rc;
}

int kio_send(Kio *k, LIBMTP_file_t *file, const unsigned char *data) {
    const char *dir = g_hash_table_lookup(k->paths, GUINT_TO_POINTER(file->parent_id));
    if (!dir || (strcmp(dir, "/documents") && strcmp(dir, "/system/thumbnails")))
        return -1;
    g_autofree char *path = g_build_filename(dir, file->filename, NULL);
    // KMTPd does not offer an exclusive-create operation. Cross-check the
    // directory listing with its exact-path metadata before sending.
    g_autoptr(GVariant) prior = call(k, k->storage, STORAGE, "getFileMetadata",
                                     g_variant_new("(s)", path), "(" FILE_FIELDS ")");
    guint32 existing;
    if (!prior)
        return -1;
    g_variant_get(prior, "((uuu&stx&s))", &existing, NULL, NULL, NULL, NULL, NULL, NULL);
    if (existing)
        return -1;
    int fd = memfd_create("hanni-send", MFD_CLOEXEC | MFD_ALLOW_SEALING);
    if (fd < 0)
        return -1;
    gboolean ok = write(fd, data, file->filesize) == (ssize_t)file->filesize &&
                  !fcntl(fd, F_ADD_SEALS, F_SEAL_WRITE | F_SEAL_GROW | F_SEAL_SHRINK) &&
                  !lseek(fd, 0, SEEK_SET) && copy_fd(k, "sendFileFromFileDescriptor", path, fd);
    close(fd);
    if (!ok)
        return -1;
    // KMTPd doesn't return a create handle. Resolve the exact new file,
    // then let the common protocol re-list and verify its contents.
    g_autoptr(GVariant) meta = call(k, k->storage, STORAGE, "getFileMetadata",
                                    g_variant_new("(s)", path), "(" FILE_FIELDS ")");
    if (!meta)
        return -1;
    guint32 parent, store;
    const char *name;
    guint64 size;
    g_variant_get(meta, "((uuu&stx&s))", &file->item_id, &parent, &store, &name, &size, NULL, NULL);
    return parent == file->parent_id && store == k->store_id && size == file->filesize &&
                   !strcmp(name, file->filename)
               ? 0
               : -1;
}
