/* Private state, never allocated by the Rust or JS host. */
#ifndef CAVETTO_VIDEO_INTERNAL_H
#define CAVETTO_VIDEO_INTERNAL_H
#include "decoder.h"
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/mem.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>

#define CV_MAX_PIXELS (3840 * 2160)
#define CV_MAX_TIME_US (86400LL * AV_TIME_BASE)
#define CV_AUDIO_RATE 48000
#define CV_MAX_PACKET (32 * 1024 * 1024)

struct CvDecoder {
    CvRead read;
    void *opaque;
    int64_t length, offset;
    int budget;
    AVIOContext *io;
    AVFormatContext *format;
    AVPacket *packet;
    AVFrame *frame;
    int video, audio, video_probe;
    AVCodecContext *picture, *sound, *receiving;
    enum { READING, DRAIN_VIDEO, DRAIN_AUDIO, DRAIN_RESAMPLER, FINISHED } state;
    int64_t origin, duration, target, pts, next_video, next_audio;
    struct SwsContext *sws;
    SwrContext *swr;
    AVChannelLayout input_layout;
    int input_rate, input_format;
    uint8_t *rgba, *oriented, *pcm;
    unsigned rgba_size, oriented_size, pcm_size;
    const uint8_t *data;
    uint32_t len, width, height;
};

int cv_convert_video(CvDecoder *s, int64_t pts);
int cv_convert_audio(CvDecoder *s, int64_t pts);
int cv_flush_audio(CvDecoder *s);
#endif
