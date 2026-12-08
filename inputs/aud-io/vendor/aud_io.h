/* aud-io 0.2.0 - Windows x86/x64 shared audio broadcast. No receiver handshake. */
#ifndef AUD_IO_H
#define AUD_IO_H
#include <stdint.h>
#if defined(AUD_IO_STATIC)
#define AUD_IO_API
#elif defined(AUD_IO_BUILD)
#define AUD_IO_API __declspec(dllexport)
#else
#define AUD_IO_API __declspec(dllimport)
#endif
#ifdef __cplusplus
extern "C" {
#endif
#define AUD_IO_VERSION "0.2.0"
typedef enum aud_io_sample_type {
    AUD_IO_S16 = 1,
    AUD_IO_S24 = 2,
    AUD_IO_S32 = 3,
    AUD_IO_F32 = 4,
    AUD_IO_F64 = 5,
    AUD_IO_S8 = 6,
    AUD_IO_U8 = 7,
    AUD_IO_S64 = 8
} aud_io_sample_type;
/* Little endian, interleaved. valid_bits=0 means all storage bits.
   Integer valid bits are left aligned (e.g. 24 valid bits in S32).
   S24 means three packed bytes. Float valid_bits must be zero or 32/64.
   No channel/rate whitelist: both must be positive and fit buffer resources. */
typedef struct aud_io_format {
    uint32_t sample_rate, channels, sample_type, valid_bits;
} aud_io_format;
typedef struct aud_io_source {
    char name[65];
    aud_io_format format;
    uint64_t generation;
} aud_io_source;
typedef struct aud_io_sender aud_io_sender;
typedef struct aud_io_receiver aud_io_receiver;
typedef struct aud_io_watch aud_io_watch;
enum { AUD_IO_OK = 0, AUD_IO_INVALID = -1, AUD_IO_SYSTEM = -2, AUD_IO_NOT_FOUND = -3 };
enum { AUD_IO_WAITING = 1, AUD_IO_UNDERRUN = 2, AUD_IO_DISCONTINUITY = 4 };
typedef struct aud_io_read_result {
    uint32_t frames; /* frames containing source data; remainder is silence padded */
    uint32_t flags;
    aud_io_format format; /* output format of THIS call, including native reads */
    uint64_t generation;
} aud_io_read_result;
/* Control functions: non-audio threads only. Names are case sensitive and match
   ^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$ . One name identifies one system mapping.
   Empty enumeration is success, not an error. Lists are immutable owned snapshots. */
AUD_IO_API const char *aud_io_version(void);
AUD_IO_API const char *aud_io_last_error(void); /* thread-local, control calls only */
AUD_IO_API uint32_t aud_io_sample_bytes(uint32_t sample_type);
AUD_IO_API int aud_io_list_sources(aud_io_source **sources, uint32_t *count);
AUD_IO_API void aud_io_free_sources(aud_io_source *sources);
/* Query one source without creating a receiver or background worker. */
AUD_IO_API int aud_io_get_source(const char *name, aud_io_source *source);
/* Name collisions append _1, _2, etc. Query the assigned name with sender_info.
   Persist the returned name for reconnecting. Restarting the same name reuses
   its one mapping safely even if receivers still hold the previous generation. */
AUD_IO_API int aud_io_sender_open(const char *name, const aud_io_format *format,
                                  aud_io_sender **sender);
AUD_IO_API int aud_io_sender_info(aud_io_sender *, aud_io_source *);
/* Serialize set_format/close with write on the sender side, between callbacks.
   set_format updates one format header and publishes a new generation.
   No receiver acknowledgement, regardless of receiver count. */
AUD_IO_API int aud_io_sender_set_format(aud_io_sender *, const aud_io_format *);
/* Optional UTF-8 display alias, up to 1024 bytes. NULL or "" clears it.
   Call on the control thread, serialized with other sender control calls. */
AUD_IO_API int aud_io_sender_set_alias(aud_io_sender *, const char *alias);
AUD_IO_API void aud_io_sender_close(aud_io_sender *);
/* output_format=NULL selects exact native PCM mode (no conversion).
   Otherwise read returns the requested fixed format across source changes.
   Opening a missing source succeeds in WAITING. */
AUD_IO_API int aud_io_receiver_open(const char *selector, const aud_io_format *output_format,
                                    aud_io_receiver **receiver);
AUD_IO_API int aud_io_receiver_set_source(aud_io_receiver *, const char *selector);
AUD_IO_API int aud_io_receiver_info(aud_io_receiver *, aud_io_source *);
AUD_IO_API void aud_io_receiver_close(aud_io_receiver *);
/* Audio entry points: one writer/reader per handle; max 8192 frames / 32 MiB
   per call. A source frame must fit half the 32 MiB shared payload.
   No allocations, locks, OS notification or waiting. Buffers are borrowed only
   for this call. write returns accepted frames (0 on invalid parameters).
   read fills missing data with silence (128 for fixed U8, otherwise zero).
   A sender may pause writes and resume on the same handle. Only the returned
   frames prefix contains source audio. Padding does not advance the source
   timeline and must not be enqueued as source audio. A playback client may
   render local silence when empty. On resuming, play from the first unconsumed
   valid frame unless intentionally discarding backlog, for example on reset.
   Invalid buffers are rejected without touching memory. Native reads return actual format
   atomically with the data, so format changes cannot overrun a caller buffer.
   Do not close a handle until its audio calls have stopped.
   set_source may run concurrently with read. Info queries are non-audio calls. */
AUD_IO_API uint32_t aud_io_sender_write(aud_io_sender *, const void *pcm, uint64_t buffer_bytes,
                                        uint32_t frames);
AUD_IO_API aud_io_read_result aud_io_receiver_read(aud_io_receiver *, void *pcm,
                                                   uint64_t buffer_bytes, uint32_t frames);
/* Optional discovery subscription. Initial snapshot followed by changed snapshots,
   callbacks serialized on SDK non-audio worker; list borrowed until return.
   Do not call close from inside its own callback. close joins all callbacks. */
typedef void (*aud_io_sources_changed)(void *user, const aud_io_source *, uint32_t);
AUD_IO_API int aud_io_watch_sources(aud_io_sources_changed, void *, aud_io_watch **);
#define AUD_IO_ALIAS_CAPACITY 1025
typedef struct aud_io_source_alias {
    char name[65];
    char alias[AUD_IO_ALIAS_CAPACITY];
} aud_io_source_alias;
typedef void (*aud_io_aliases_changed)(void *user, const aud_io_source_alias *, uint32_t);
/* Alias-aware discovery. Arrays and strings are borrowed until callback return.
   Each entry always carries the exact name to use for receiver_open. */
AUD_IO_API int aud_io_list_source_aliases(aud_io_aliases_changed, void *);
AUD_IO_API int aud_io_watch_source_aliases(aud_io_aliases_changed, void *, aud_io_watch **);
AUD_IO_API void aud_io_watch_close(aud_io_watch *);
#ifdef __cplusplus
}
#endif
#endif
