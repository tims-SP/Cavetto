/* Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
 * Private ABI between the linked decoder, the native worker and the Web worker.
 * A handle belongs to one thread. cv_close consumes it. cv_data borrows tightly
 * packed RGBA8 or interleaved stereo 48 kHz float PCM until next/seek/close.
 * Timestamps and durations are microseconds. A successful seek is a request,
 * not confirmation that the next frame has reached the display.
 */
#ifndef CAVETTO_VIDEO_DECODER_H
#define CAVETTO_VIDEO_DECODER_H
#include <stdint.h>

typedef struct CvDecoder CvDecoder;
enum { CV_END = 0, CV_VIDEO = 1, CV_AUDIO = 2, CV_AGAIN = 3 };
typedef int32_t (*CvRead)(void *opaque, int64_t offset, uint8_t *out, int32_t size);

#ifdef __wasm__
CvDecoder *cv_open(int64_t length);
#else
/* read and its context must remain valid until cv_close, including during seek.
 * Return the number of bytes read, zero for EOF or a negative value on error. */
CvDecoder *cv_open_io(int64_t length, CvRead read, void *opaque);
/* Inspect decoded picture timing without producing pixels or decoding audio. */
CvDecoder *cv_open_video_probe_io(int64_t length, CvRead read, void *opaque);
/* Exclusive end of the most recent CV_VIDEO output, before the next read. */
int64_t cv_video_end_us(const CvDecoder *s);
/* Known video-track timeline end, or -1; never the container/audio duration. */
int64_t cv_video_track_end_us(const CvDecoder *s);
#endif
void cv_close(CvDecoder *s);
int32_t cv_next(CvDecoder *s);
int32_t cv_seek(CvDecoder *s, int64_t position_us);
int64_t cv_duration_us(const CvDecoder *s);
int32_t cv_has_audio(const CvDecoder *s);
int64_t cv_pts_us(const CvDecoder *s);
const uint8_t *cv_data(const CvDecoder *s);
uint32_t cv_len(const CvDecoder *s);
uint32_t cv_width(const CvDecoder *s);
uint32_t cv_height(const CvDecoder *s);
#endif
