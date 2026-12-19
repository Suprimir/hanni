// KDE's existing KMTPd connection. All calls stay within one helper session.
#pragma once
#include <glib.h>
#include <libmtp.h>

typedef struct Kio Kio;
Kio *kio_open(uint32_t bus, uint8_t number, LIBMTP_devicestorage_t *storage);
void kio_close(Kio *k);
LIBMTP_file_t *kio_list(Kio *k, uint32_t parent, gboolean *failed);
int kio_read(Kio *k, uint32_t id, uint64_t size, MTPDataPutFunc put, void *ctx);
int kio_send(Kio *k, LIBMTP_file_t *file, const unsigned char *data);
int kio_delete(Kio *k, uint32_t id);
