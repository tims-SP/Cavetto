/* AV display matrices map (x,y) to (a*x+c*y,b*x+d*y). Translation is
 * normalized by placing the rotated bounding box at (0,0). Reject skew or
 * arbitrary transforms that this quarter-turn output cannot represent. */
#ifndef CAVETTO_VIDEO_ORIENTATION_H
#define CAVETTO_VIDEO_ORIENTATION_H
#include "internal.h"
#include <string.h>

static int display_transform(const AVStream *track, const AVFrame *frame,
                             int *angle, int *flip_x) {
    const AVFrameSideData *f = av_frame_get_side_data(frame, AV_FRAME_DATA_DISPLAYMATRIX);
    const AVCodecParameters *par = track->codecpar;
    const AVPacketSideData *p = av_packet_side_data_get(
        par->coded_side_data, par->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    *angle = *flip_x = 0;
    if (!f && !p) return 0;
    int32_t m[9];
    if ((f ? f->size : p->size) < sizeof(m)) return AVERROR_INVALIDDATA;
    memcpy(m, f ? f->data : p->data, sizeof(m));
    if (m[2] || m[5] || m[8] <= 0) return AVERROR(ENOSYS);
    if (m[0] && m[4] && !m[1] && !m[3]) {
        *angle = m[4] < 0 ? 180 : 0;
        *flip_x = (m[0] < 0) != (m[4] < 0);
    } else if (m[1] && m[3] && !m[0] && !m[4]) {
        *angle = m[3] < 0 ? 90 : 270;
        *flip_x = (m[1] < 0) == (m[3] < 0);
    } else return AVERROR(ENOSYS);
    return 0;
}

/* Source and destination are distinct checked RGBA buffers of width*height
 * pixels. Mirror horizontally in source space before clockwise rotation. */
static void orient_rgba(const uint8_t *src, int width, int height, int angle,
                        int flip_x, uint8_t *dst) {
    const int stride = angle == 90 || angle == 270 ? height : width;
    for (int sy = 0; sy < height; ++sy) {
        for (int sx = 0; sx < width; ++sx) {
            int mx = flip_x ? width - 1 - sx : sx;
            int dx, dy;
            switch (angle) {
            case 90: dx = height - 1 - sy; dy = mx; break;
            case 180: dx = width - 1 - mx; dy = height - 1 - sy; break;
            case 270: dx = sy; dy = width - 1 - mx; break;
            default: dx = mx; dy = sy; break;
            }
            memcpy(dst + (dy * stride + dx) * 4, src + (sy * width + sx) * 4, 4);
        }
    }
}
#endif
