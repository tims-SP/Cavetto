/* Only the two compiled container readers can consume this byte source.
 * No names, external playlists, sidecars or credentials cross the ABI. */
#include "internal.h"
#include <errno.h>
#include <stdio.h>

static int deny_open(AVFormatContext *f, AVIOContext **pb, const char *url, int flags,
                     AVDictionary **opts) {
    (void)f; (void)pb; (void)url; (void)flags; (void)opts;
    return AVERROR(EACCES);
}

static int read_packet(void *opaque, uint8_t *dst, int len) {
    CvDecoder *s = opaque;
    if (s->offset == s->length) return AVERROR_EOF;
    if (len <= 0 || s->budget <= 0) return AVERROR(EIO);
    len = FFMIN(len, FFMIN(s->budget, s->length - s->offset));
    int n = s->read(s->opaque, s->offset, dst, len);
    /* A short read at EOF is only valid at the original size. Truncation or
     * cancellation must not look like playback reached the end. */
    if (n <= 0 || n > len) return AVERROR(EIO);
    s->offset += n;
    s->budget -= n;
    return n;
}

static int64_t seek_bytes(void *opaque, int64_t offset, int whence) {
    CvDecoder *s = opaque;
    int64_t base;
    switch (whence & ~AVSEEK_FORCE) {
    case AVSEEK_SIZE: return s->length;
    case SEEK_SET: base = 0; break;
    case SEEK_CUR: base = s->offset; break;
    case SEEK_END: base = s->length; break;
    default: return AVERROR(EINVAL);
    }
    if (offset < -base || offset > s->length - base) return AVERROR(EINVAL);
    return s->offset = base + offset;
}

static AVCodecContext *open_track(CvDecoder *s, int index) {
    AVStream *track = s->format->streams[index];
    AVCodecParameters *p = track->codecpar;
    if (track->time_base.num < 1 || track->time_base.den < 1 ||
        p->extradata_size < 0 || p->extradata_size > 1024 * 1024 ||
        p->width > 8192 || p->height > 8192 || (int64_t)p->width * p->height > CV_MAX_PIXELS ||
        p->ch_layout.nb_channels > 8 || p->sample_rate > 192000)
        return NULL;
    const AVCodec *codec = avcodec_find_decoder(p->codec_id);
    if (!codec || codec->type != p->codec_type) return NULL;
    AVCodecContext *out = avcodec_alloc_context3(codec);
    if (!out || avcodec_parameters_to_context(out, p) < 0) goto fail;
    out->pkt_timebase = track->time_base;
    /* A single decoder worker is shared by the two streams. Neither backend
     * needs cross-thread callbacks into Rust or shared Wasm memory. */
    out->thread_count = 1;
    out->max_pixels = CV_MAX_PIXELS;
    out->err_recognition = AV_EF_EXPLODE;
    if (avcodec_open2(out, codec, NULL) >= 0) return out;
fail:
    avcodec_free_context(&out);
    return NULL;
}

static int64_t to_us(const AVStream *track, int64_t pts) {
    return av_rescale_q(pts, track->time_base, AV_TIME_BASE_Q);
}

static int open_tracks(CvDecoder *s) {
    /* Both selected demuxers describe their tracks in the header. Avoid
     * avformat_find_stream_info opening codecs before we set decode limits. */
    s->video = s->audio = -1;
    for (unsigned i = 0; i < s->format->nb_streams; ++i) {
        AVStream *track = s->format->streams[i];
        enum AVMediaType kind = track->codecpar->codec_type;
        if (kind == AVMEDIA_TYPE_VIDEO && s->video < 0 &&
            !(track->disposition & AV_DISPOSITION_ATTACHED_PIC))
            s->video = (int)i;
        else if (kind == AVMEDIA_TYPE_AUDIO && s->audio < 0)
            s->audio = (int)i;
        else
            track->discard = AVDISCARD_ALL;
    }
    if (s->video < 0 || !(s->picture = open_track(s, s->video))) return -1;
    if (!s->video_probe && s->audio >= 0 && !(s->sound = open_track(s, s->audio))) return -1;
    AVStream *track = s->format->streams[s->video];
    int64_t start = s->format->start_time;
    if (start == AV_NOPTS_VALUE && track->start_time != AV_NOPTS_VALUE)
        start = to_us(track, track->start_time);
    s->origin = start == AV_NOPTS_VALUE ? 0 : start;
    if (s->origin < -CV_MAX_TIME_US || s->origin > CV_MAX_TIME_US) return -1;
    int64_t duration = s->format->duration;
    if (duration <= 0 && track->duration > 0) duration = to_us(track, track->duration);
    if (duration > CV_MAX_TIME_US) return -1;
    s->duration = duration > 0 ? duration : -1;
    return 0;
}

void cv_close(CvDecoder *s) {
    if (!s) return;
    av_frame_free(&s->frame);
    av_packet_free(&s->packet);
    avcodec_free_context(&s->picture);
    avcodec_free_context(&s->sound);
    avformat_close_input(&s->format);
    /* avformat may have replaced the buffer during probing. */
    if (s->io) av_freep(&s->io->buffer);
    avio_context_free(&s->io);
    sws_freeContext(s->sws);
    swr_free(&s->swr);
    av_channel_layout_uninit(&s->input_layout);
    av_free(s->rgba);
    av_free(s->oriented);
    av_free(s->pcm);
    av_free(s);
}

#ifdef __wasm__
__attribute__((import_module("cavetto_media"), import_name("read_at")))
extern int32_t read_at(int64_t offset, uint8_t *dst, int32_t len);
static int32_t browser_read(void *opaque, int64_t offset, uint8_t *dst, int32_t len) {
    (void)opaque;
    return read_at(offset, dst, len);
}
#endif

static CvDecoder *open_io(int64_t length, CvRead read, void *opaque, int video_probe) {
    if (!read || length < 8 || length > 512LL * 1024 * 1024) return NULL;
    CvDecoder *s = av_mallocz(sizeof(*s));
    if (!s) return NULL;
    s->length = length;
    s->read = read;
    s->opaque = opaque;
    s->video_probe = video_probe;
    s->budget = CV_MAX_PACKET;
    s->format = avformat_alloc_context();
    s->packet = av_packet_alloc();
    s->frame = av_frame_alloc();
    if (!s->format || !s->packet || !s->frame) goto fail;
    unsigned char *buffer = av_malloc(65536);
    if (!buffer) goto fail;
    s->io = avio_alloc_context(buffer, 65536, 0, s, read_packet, NULL, seek_bytes);
    if (!s->io) {
        av_free(buffer);
        goto fail;
    }
    s->format->pb = s->io;
    s->format->flags |= AVFMT_FLAG_CUSTOM_IO;
    s->format->io_open = deny_open;
    s->format->max_streams = 32;
    s->format->max_probe_packets = 64;
    s->format->probesize = 1024 * 1024;
    s->format->format_probesize = 65536;
    if (avformat_open_input(&s->format, NULL, NULL, NULL) < 0 ||
        s->io->error < 0 || open_tracks(s) < 0) goto fail;
    return s;
fail:
    cv_close(s);
    return NULL;
}

#ifdef __wasm__
CvDecoder *cv_open(int64_t length) {
    return open_io(length, browser_read, NULL, 0);
}
#else
CvDecoder *cv_open_io(int64_t length, CvRead read, void *opaque) {
    return open_io(length, read, opaque, 0);
}

CvDecoder *cv_open_video_probe_io(int64_t length, CvRead read, void *opaque) {
    return open_io(length, read, opaque, 1);
}
#endif

int32_t cv_seek(CvDecoder *s, int64_t position) {
    if (!s || position < 0 || position > CV_MAX_TIME_US ||
        (s->duration > 0 && position >= s->duration))
        return AVERROR(EINVAL);
    /* Index entries can start after the first audio priming packet. A
     * timestamp-zero seek with flushed decoders drops Opus/Vorbis samples
     * and does not reset AAC overlap state. Reopen the same bounded reader
     * for a true restart. Keep the caller's handle stable and rebind the
     * only callback whose opaque pointer refers back to this struct. */
    const int64_t preroll = 150000;
    if (position <= preroll) {
        CvDecoder *fresh = open_io(s->length, s->read, s->opaque, s->video_probe);
        if (!fresh) return AVERROR_INVALIDDATA;
        CvDecoder old = *s;
        *s = *fresh;
        *fresh = old;
        s->io->opaque = s;
        fresh->io->opaque = fresh;
        cv_close(fresh);
        s->target = position;
        return 0;
    }
    AVStream *track = s->format->streams[s->video];
    int64_t pts = av_rescale_q_rnd(position - preroll + s->origin, AV_TIME_BASE_Q, track->time_base,
                                  AV_ROUND_DOWN);
    s->budget = CV_MAX_PACKET;
    int r = av_seek_frame(s->format, s->video, pts, AVSEEK_FLAG_BACKWARD);
    if (r < 0) return r;
    avcodec_flush_buffers(s->picture);
    if (s->sound) avcodec_flush_buffers(s->sound);
    av_packet_unref(s->packet);
    av_frame_unref(s->frame);
    swr_free(&s->swr);
    av_channel_layout_uninit(&s->input_layout);
    s->data = NULL;
    s->len = 0;
    s->receiving = NULL;
    s->state = READING;
    s->target = s->next_video = s->next_audio = position;
    return 0;
}

/* Feed at most one packet per step. The host keeps pumping CV_AGAIN, checking
 * pending cancel, seek and pause commands even while skipping to a keyframe. */
static int feed(CvDecoder *s) {
    AVCodecContext *out = NULL;
    AVPacket *packet = NULL;
    if (s->state == READING) {
        s->budget = CV_MAX_PACKET;
        int r = av_read_frame(s->format, s->packet);
        if (s->io->error < 0) return s->io->error;
        if (r == AVERROR_EOF) s->state = DRAIN_VIDEO;
        else if (r < 0) return r;
        else {
            packet = s->packet;
            if (packet->size < 0 || packet->size > CV_MAX_PACKET) return AVERROR_INVALIDDATA;
            if (packet->stream_index == s->video) out = s->picture;
            else if (packet->stream_index == s->audio) out = s->sound;
            if (!out) {
                av_packet_unref(packet);
                return CV_AGAIN;
            }
        }
    }
    if (s->state == DRAIN_VIDEO) {
        s->state = DRAIN_AUDIO;
        out = s->picture;
    } else if (s->state == DRAIN_AUDIO) {
        s->state = DRAIN_RESAMPLER;
        out = s->sound;
    }
    if (!out) return cv_flush_audio(s);
    int r = avcodec_send_packet(out, packet);
    if (packet) av_packet_unref(packet);
    if (r < 0) return r;
    s->receiving = out;
    return CV_AGAIN;
}

int32_t cv_next(CvDecoder *s) {
    if (!s) return AVERROR(EINVAL);
    s->data = NULL;
    s->len = 0;
    if (!s->receiving) {
        if (s->state == FINISHED) return CV_END;
        int result = feed(s);
        if (!s->receiving) return result;
    }
    int r = avcodec_receive_frame(s->receiving, s->frame);
    if (r == AVERROR(EAGAIN) || r == AVERROR_EOF) {
        s->receiving = NULL;
        return CV_AGAIN;
    }
    if (r < 0) return r;
    int video = s->receiving == s->picture;
    AVStream *track = s->format->streams[video ? s->video : s->audio];
    int64_t pts = s->frame->best_effort_timestamp;
    if (pts == AV_NOPTS_VALUE) pts = video ? s->next_video : s->next_audio;
    else {
        pts = to_us(track, pts);
        if (pts < s->origin - CV_MAX_TIME_US || pts > s->origin + CV_MAX_TIME_US)
            return AVERROR_INVALIDDATA;
        pts -= s->origin;
    }
    r = video ? cv_convert_video(s, pts) : cv_convert_audio(s, pts);
    av_frame_unref(s->frame);
    return r;
}

int64_t cv_duration_us(const CvDecoder *s) { return s ? s->duration : -1; }
int32_t cv_has_audio(const CvDecoder *s) { return s && s->sound; }
int64_t cv_pts_us(const CvDecoder *s) { return s ? s->pts : -1; }
#ifndef __wasm__
int64_t cv_video_end_us(const CvDecoder *s) { return s ? s->next_video : -1; }
int64_t cv_video_track_end_us(const CvDecoder *s) {
    if (!s || s->video < 0) return -1;
    const AVStream *track = s->format->streams[s->video];
    if (track->start_time == AV_NOPTS_VALUE || track->duration <= 0 ||
        track->time_base.num <= 0 || track->time_base.den <= 0) return -1;
    int64_t start = to_us(track, track->start_time);
    int64_t duration = to_us(track, track->duration);
    if (start < -CV_MAX_TIME_US || start > CV_MAX_TIME_US ||
        duration <= 0 || duration > CV_MAX_TIME_US) return -1;
    /* Each operand is bounded before addition/subtraction. Unknown track
     * timing must not be inferred from tags or the longer audio timeline. */
    int64_t end = start - s->origin + duration;
    return end > 0 && end <= CV_MAX_TIME_US ? end : -1;
}
#endif
const uint8_t *cv_data(const CvDecoder *s) { return s ? s->data : NULL; }
uint32_t cv_len(const CvDecoder *s) { return s ? s->len : 0; }
uint32_t cv_width(const CvDecoder *s) { return s ? s->width : 0; }
uint32_t cv_height(const CvDecoder *s) { return s ? s->height : 0; }
