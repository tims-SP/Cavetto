/* Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
 * Native worker only. All counts on this side of the ABI are stereo frames.
 * The owner calls every function on one thread and closes the handle once.
 * Only the device callback may consume the ring. It never calls the Host.
 */
#ifndef CAVETTO_VIDEO_AUDIO_H
#define CAVETTO_VIDEO_AUDIO_H
#include <stdint.h>

typedef struct CvAudio CvAudio;
CvAudio *cv_audio_open(void);
void cv_audio_close(CvAudio *audio);
/* Called after flush. The input stays at 48 kHz in media time. */
void cv_audio_set_double_speed(CvAudio *audio, int32_t enabled);
int32_t cv_audio_play(CvAudio *audio);
int32_t cv_audio_pause(CvAudio *audio);
int32_t cv_audio_flush(CvAudio *audio);
/* Accept a prefix of frames, zero when full, negative on device failure.
 * samples borrows exactly frames * 2 floats for the duration of this call. */
int32_t cv_audio_push(CvAudio *audio, const float *samples, uint32_t frames);
uint32_t cv_audio_queued(CvAudio *audio);
#endif
