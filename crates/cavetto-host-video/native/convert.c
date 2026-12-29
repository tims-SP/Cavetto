/* Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
 * Common conversion path for the linked desktop and WebAssembly decoder.
 * No UI, clock or device ownership here. */
#include "internal.h"
#include <errno.h>
#include <math.h>
#include "orientation.h"

static int matrix_for(const AVFrame *f) {
    switch (f->colorspace) {
    case AVCOL_SPC_BT709: return SWS_CS_ITU709;
    case AVCOL_SPC_BT470BG:
    case AVCOL_SPC_SMPTE170M: return SWS_CS_ITU601;
    case AVCOL_SPC_BT2020_NCL: return SWS_CS_BT2020;
    default: return SWS_CS_DEFAULT;
    }
}

int cv_convert_video(CvDecoder *s, int64_t pts) {
    AVFrame *f = s->frame;
    int w = f->width, h = f->height;
    if (w <= 0 || h <= 0 || w > 8192 || h > 8192 || w * h > CV_MAX_PIXELS ||
        !sws_isSupportedInput(f->format))
        return AVERROR_INVALIDDATA;
    AVStream *track = s->format->streams[s->video];
    int64_t duration = f->duration > 0
        ? av_rescale_q(f->duration, track->time_base, AV_TIME_BASE_Q) : 0;
    if (duration <= 0 && track->avg_frame_rate.num > 0 && track->avg_frame_rate.den > 0)
        duration = av_rescale_q(1, av_inv_q(track->avg_frame_rate), AV_TIME_BASE_Q);
    if (duration < 0 || duration > CV_MAX_TIME_US) return AVERROR_INVALIDDATA;
    s->next_video = pts + duration;
    /* The frame covering the target is visible even when no later frame
     * exists (e.g. a seek into the last half-second of a 1 fps clip). */
    if (pts < s->target && s->next_video <= s->target) return CV_AGAIN;
    if (s->video_probe) return CV_VIDEO;
    /* This output is SDR. Never display an untreated HDR frame as if it had
     * been converted for the display. */
    if (f->color_trc == AVCOL_TRC_SMPTE2084 || f->color_trc == AVCOL_TRC_ARIB_STD_B67)
        return AVERROR(ENOSYS);
    int angle, flip;
    int result = display_transform(track, f, &angle, &flip);
    if (result < 0) return result;
    AVRational sar = av_guess_sample_aspect_ratio(s->format, track, f);
    int display_w = w;
    if (sar.num > 0 && sar.den > 0 && sar.num != sar.den) {
        int64_t scaled = av_rescale(w, sar.num, sar.den);
        if (scaled < 1 || scaled > 8192 || scaled * h > CV_MAX_PIXELS)
            return AVERROR_INVALIDDATA;
        display_w = (int)scaled;
    }
    s->sws = sws_getCachedContext(s->sws, w, h, f->format, display_w, h, AV_PIX_FMT_RGBA,
                                  SWS_BILINEAR | SWS_ACCURATE_RND, NULL, NULL, NULL);
    if (!s->sws) return AVERROR(ENOMEM);
    const int *matrix = sws_getCoefficients(matrix_for(f));
    int r = sws_setColorspaceDetails(s->sws, matrix, f->color_range == AVCOL_RANGE_JPEG,
                                     matrix, 1, 0, 1 << 16, 1 << 16);
    if (r < 0) return r;
    w = display_w;
    unsigned size = (unsigned)(w * h) * 4;
    av_fast_malloc(&s->rgba, &s->rgba_size, size + AV_INPUT_BUFFER_PADDING_SIZE);
    if (!s->rgba) return AVERROR(ENOMEM);
    uint8_t *out[4] = {s->rgba, NULL, NULL, NULL};
    int pitch[4] = {w * 4, 0, 0, 0};
    if (sws_scale(s->sws, (const uint8_t *const *)f->data, f->linesize, 0, h, out, pitch) != h)
        return AVERROR_INVALIDDATA;
    s->pts = FFMAX(pts, s->target);
    s->data = s->rgba;
    s->width = w;
    s->height = h;
    if (angle || flip) {
        av_fast_malloc(&s->oriented, &s->oriented_size, size);
        if (!s->oriented) return AVERROR(ENOMEM);
        orient_rgba(s->rgba, w, h, angle, flip, s->oriented);
        s->data = s->oriented;
        if (angle == 90 || angle == 270) {
            s->width = h;
            s->height = w;
        }
    }
    s->len = size;
    return CV_VIDEO;
}

static int setup_resampler(CvDecoder *s) {
    AVFrame *f = s->frame;
    if (f->sample_rate < 8000 || f->sample_rate > 192000 ||
        f->ch_layout.nb_channels < 1 || f->ch_layout.nb_channels > 8 ||
        !av_channel_layout_check(&f->ch_layout))
        return AVERROR_INVALIDDATA;
    if (s->swr && s->input_rate == f->sample_rate && s->input_format == f->format &&
        av_channel_layout_compare(&s->input_layout, &f->ch_layout) == 0)
        return 0;
    swr_free(&s->swr);
    av_channel_layout_uninit(&s->input_layout);
    AVChannelLayout stereo = AV_CHANNEL_LAYOUT_STEREO;
    int r = av_channel_layout_copy(&s->input_layout, &f->ch_layout);
    if (r < 0) return r;
    s->input_rate = f->sample_rate;
    s->input_format = f->format;
    r = swr_alloc_set_opts2(&s->swr, &stereo, AV_SAMPLE_FMT_FLT, CV_AUDIO_RATE,
                            &s->input_layout, f->format, f->sample_rate, 0, NULL);
    if (r < 0) return r;
    return swr_init(s->swr);
}

static int output_pcm(CvDecoder *s, int64_t pts, const uint8_t **data, int samples) {
    int capacity = swr_get_out_samples(s->swr, samples);
    if (capacity < 0 || capacity > CV_AUDIO_RATE * 4) return AVERROR_INVALIDDATA;
    const int stride = 2 * sizeof(float);
    av_fast_malloc(&s->pcm, &s->pcm_size, capacity * stride + AV_INPUT_BUFFER_PADDING_SIZE);
    if (!s->pcm) return AVERROR(ENOMEM);
    int n = swr_convert(s->swr, &s->pcm, capacity, data, samples);
    if (n < 0) return n;
    if (!n) {
        if (data) return CV_AGAIN;
        s->state = FINISHED;
        return CV_END;
    }
    s->next_audio = pts + av_rescale(n, AV_TIME_BASE, CV_AUDIO_RATE);
    int64_t skip = 0;
    if (pts < s->target) {
        skip = av_rescale_rnd(s->target - pts, CV_AUDIO_RATE, AV_TIME_BASE, AV_ROUND_UP);
        if (skip >= n) return CV_AGAIN;
    }
    /* NaNs, infinities and over-range samples must not reach the audio device. */
    float *pcm = (float *)s->pcm;
    for (int i = 2 * (int)skip; i < n * 2; ++i) {
        float v = pcm[i];
        pcm[i] = !isfinite(v) ? 0 : v < -1 ? -1 : v > 1 ? 1 : v;
    }
    s->pts = pts + av_rescale(skip, AV_TIME_BASE, CV_AUDIO_RATE);
    s->data = s->pcm + skip * stride;
    s->len = (n - (int)skip) * stride;
    return CV_AUDIO;
}

int cv_convert_audio(CvDecoder *s, int64_t pts) {
    if (s->frame->nb_samples <= 0 || s->frame->nb_samples > 192000)
        return AVERROR_INVALIDDATA;
    int r = setup_resampler(s);
    if (r < 0) return r;
    int64_t delay = swr_get_delay(s->swr, AV_TIME_BASE);
    if (delay < 0 || delay > 4 * AV_TIME_BASE) return AVERROR_INVALIDDATA;
    /* A synthesized timestamp starts at the previous output tail. Only a
     * real input timestamp still includes the pending resampling delay. */
    if (s->frame->best_effort_timestamp != AV_NOPTS_VALUE) pts -= delay;
    return output_pcm(s, pts, (const uint8_t **)s->frame->extended_data, s->frame->nb_samples);
}

int cv_flush_audio(CvDecoder *s) {
    if (!s->swr) {
        s->state = FINISHED;
        return CV_END;
    }
    return output_pcm(s, s->next_audio, NULL, 0);
}
