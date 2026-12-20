/* Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
 * Only device output and a single-producer/single-consumer ring are needed.
 * The decoder supplies interleaved stereo f32 PCM at 48 kHz. Do not enable
 * a silent fallback when real output cannot be opened.
 */
#include "audio.h"
#include <stdlib.h>
#include <string.h>

#define MA_ENABLE_ONLY_SPECIFIC_BACKENDS
#define MA_ENABLE_WASAPI
#define MA_ENABLE_COREAUDIO
#define MA_ENABLE_AAUDIO
/* The default ALSA PCM routes through the system PipeWire/Pulse plugin
 * where configured. A failed direct Pulse probe in miniaudio 0.11.23
 * leaks a pa_context on each open when there is no daemon. */
#define MA_ENABLE_ALSA
#define MA_NO_DECODING
#define MA_NO_ENCODING
#define MA_NO_ENGINE
#define MA_NO_NODE_GRAPH
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_GENERATION
#define MA_NO_WAV
#define MA_NO_FLAC
#define MA_NO_MP3
#ifdef __APPLE__
#define MA_NO_RUNTIME_LINKING
#endif
#define MINIAUDIO_IMPLEMENTATION
#include "miniaudio.h"

enum { CV_PLAYBACK_RATE = 48000, CV_CHANNELS = 2, CV_CAPACITY = CV_PLAYBACK_RATE / 4 };
struct CvAudio {
    ma_pcm_rb queue;
    ma_device device;
    int ready, playing, double_speed;
};

/* Real-time thread. The queue is stable until device shutdown completes.
 * A short read leaves silence. It never advances the media clock for a gap. */
static void render(ma_device *device, void *out, const void *input, ma_uint32 frames) {
    CvAudio *audio = device->pUserData;
    float *dst = out;
    (void)input;
    memset(dst, 0, (size_t)frames * CV_CHANNELS * sizeof(float));
    /* Only read what was available on entry, in at most two spans. */
    ma_uint32 available = ma_pcm_rb_available_read(&audio->queue);
    if (frames > available) frames = available;
    while (frames) {
        ma_uint32 count = frames;
        void *src = NULL;
        if (ma_pcm_rb_acquire_read(&audio->queue, &count, &src) != MA_SUCCESS || !count) break;
        memcpy(dst, src, count * CV_CHANNELS * sizeof(float));
        if (ma_pcm_rb_commit_read(&audio->queue, count) != MA_SUCCESS) break;
        dst += count * CV_CHANNELS;
        frames -= count;
    }
}

static int32_t open_device(CvAudio *audio) {
    ma_device_config config = ma_device_config_init(ma_device_type_playback);
    config.playback.format = ma_format_f32;
    config.playback.channels = CV_CHANNELS;
    config.sampleRate = CV_PLAYBACK_RATE * (audio->double_speed ? 2 : 1);
    config.periodSizeInFrames = config.sampleRate / 100;
    config.periods = 3;
    config.noPreSilencedOutputBuffer = MA_TRUE;
    config.noFixedSizedCallback = MA_TRUE;
    config.dataCallback = render;
    config.pUserData = audio;
    ma_result result = ma_device_init(NULL, &config, &audio->device);
    audio->ready = result == MA_SUCCESS;
    audio->playing = 0;
    return result;
}

CvAudio *cv_audio_open(void) {
    CvAudio *audio = calloc(1, sizeof(*audio));
    if (!audio) return NULL;
    if (ma_pcm_rb_init(ma_format_f32, CV_CHANNELS, CV_CAPACITY, NULL, NULL, &audio->queue) != MA_SUCCESS) {
        free(audio);
        return NULL;
    }
    if (open_device(audio) != MA_SUCCESS) {
        cv_audio_close(audio);
        return NULL;
    }
    return audio;
}

void cv_audio_close(CvAudio *audio) {
    if (!audio) return;
    if (audio->ready) ma_device_uninit(&audio->device);
    ma_pcm_rb_uninit(&audio->queue);
    free(audio);
}

int32_t cv_audio_play(CvAudio *audio) {
    if (!audio->ready) {
        ma_result opened = open_device(audio);
        if (opened != MA_SUCCESS) return opened;
    }
    if (audio->playing && ma_device_is_started(&audio->device)) return MA_SUCCESS;
    ma_result result = ma_device_start(&audio->device);
    if (result == MA_SUCCESS) audio->playing = 1;
    return result;
}

int32_t cv_audio_pause(CvAudio *audio) {
    /* Retire the previous callback before returning. Recycling the same
     * stopped ALSA stream can leave a pending wakeup for the next play.
     * Keep the queued media and reopen lazily on resume. */
    if (audio->ready) {
        ma_device_uninit(&audio->device);
        audio->ready = audio->playing = 0;
    }
    return MA_SUCCESS;
}

void cv_audio_set_double_speed(CvAudio *audio, int32_t enabled) {
    if (audio->double_speed != !!enabled) {
        cv_audio_pause(audio);
        audio->double_speed = !!enabled;
    }
}

int32_t cv_audio_flush(CvAudio *audio) {
    /* Drop backend buffers and the converter before resetting the ring.
     * Keep a freshly opened, unused device available for the first play. */
    if (audio->playing) cv_audio_pause(audio);
    ma_pcm_rb_reset(&audio->queue);
    return MA_SUCCESS;
}

int32_t cv_audio_push(CvAudio *audio, const float *samples, uint32_t frames) {
    if (audio->playing && !ma_device_is_started(&audio->device)) {
        return MA_DEVICE_NOT_STARTED;
    }
    ma_uint32 available = ma_pcm_rb_available_write(&audio->queue);
    if (frames > available) frames = available;
    ma_uint32 accepted = 0;
    while (accepted < frames) {
        ma_uint32 count = frames - accepted;
        void *buffer = NULL;
        if (ma_pcm_rb_acquire_write(&audio->queue, &count, &buffer) != MA_SUCCESS || !count) break;
        float *dst = buffer;
        /* Keep non-finite decoder output out of device format converters. */
        for (ma_uint32 i = 0; i < count * CV_CHANNELS; ++i) {
            float value = *samples++;
            if (value < -1.0f) value = -1.0f;
            if (value > 1.0f) value = 1.0f;
            dst[i] = value == value ? value : 0.0f;
        }
        if (ma_pcm_rb_commit_write(&audio->queue, count) != MA_SUCCESS) break;
        accepted += count;
    }
    return (int32_t)accepted;
}

uint32_t cv_audio_queued(CvAudio *audio) {
    return ma_pcm_rb_available_read(&audio->queue);
}
