// Use the host's GIO and GVfs modules, never the AppImage's Qt library path.
// No shell, URI parsing, forced unmount, eject or USB reset.
#include <gio/gio.h>
#include <unistd.h>

static void finished(GObject *mount, GAsyncResult *result, gpointer data) {
    int *status = data;
    *status = g_mount_unmount_with_operation_finish(G_MOUNT(mount), result, NULL) ? 0 : 2;
}

int main(int argc, char **argv) {
    if (argc != 3 || (strcmp(argv[1], "check") && strcmp(argv[1], "release")) ||
        !g_regex_match_simple("^[0-9]{3}/[0-9]{3}$", argv[2], 0, 0))
        return 2;
    alarm(12);
    g_autofree char *device = g_strconcat("/dev/bus/usb/", argv[2], NULL);
    g_autoptr(GVolumeMonitor) monitor = g_volume_monitor_get();
    // GVfs links MTP volumes to their shadow mounts in an idle callback.
    while (g_main_context_iteration(NULL, FALSE))
        ;
    g_autolist(GVolume) volumes = g_volume_monitor_get_volumes(monitor);
    g_autoptr(GMount) match = NULL;
    for (GList *it = volumes; it; it = it->next) {
        GVolume *volume = it->data;
        g_autofree char *node = g_volume_get_identifier(volume, G_VOLUME_IDENTIFIER_KIND_UNIX_DEVICE);
        if (g_strcmp0(device, node))
            continue;
        g_autoptr(GMount) mount = g_volume_get_mount(volume);
        if (!mount)
            continue;
        g_autoptr(GFile) root = g_mount_get_root(mount);
        if (!g_file_has_uri_scheme(root, "mtp"))
            continue;
        if (match || !g_mount_can_unmount(mount))
            return 2;
        match = g_steal_pointer(&mount);
    }
    if (!match)
        return 1;
    if (!strcmp(argv[1], "check"))
        return 0;
    int status = -1;
    g_mount_unmount_with_operation(match, G_MOUNT_UNMOUNT_NONE, NULL, NULL, finished, &status);
    while (status < 0)
        g_main_context_iteration(NULL, TRUE);
    return status;
}
