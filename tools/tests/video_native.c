/* Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002).
 * Link this test to the production decoder.c, convert.c and static FFmpeg.
 * Pass a single fixture directory. All clips use a moving 4 s, 320x180,
 * square-pixel yuv420p testsrc2 pattern at 15 fps unless specified.
 *   avc-video.mp4  H.264, silent      low-fps.mp4  H.264, silent, 2 fps
 *   avc.mp4        H.264 + AAC-LC     part2.mp4    MPEG-4 Part 2 + AAC-LC (>64 KiB)
 *   vp8.mkv        VP8 + Vorbis       vp9.webm     VP9 + Opus
 * Audio inputs are mono sine waves at 44100 Hz (48000 for Opus).
 * stdout is JSON. Optionally provide a new, private output path for the
 * interleaved f32le samples consumed by video_decoder.cjs --native-pcm. */
#include "decoder.h"
#include <inttypes.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <libavutil/mem.h>
#include <libavutil/sha.h>

#define MAX_BYTES (INT64_C(512) * 1024 * 1024)
#define COUNT(a) (sizeof(a) / sizeof((a)[0]))
#define CHECK(test) do { if (!(test)) { \
    fprintf(stderr, "%s:%d: %s (clip %s, offset %" PRId64 ")\n", \
            __FILE__, __LINE__, #test, clip, target); exit(EXIT_FAILURE); \
} } while (0)

static FILE *pcm_dump;
static const char *clip = "reader";
static int64_t target = -1;

typedef struct {
    FILE *file;
    int64_t length, calls, bytes;
    enum { NORMAL, ERROR_READ, SHORT_EOF, OVERSIZED } fault;
    int32_t chunk;
} Source;

static int32_t file_read_at(void *opaque, int64_t offset, uint8_t *out, int32_t len) {
    Source *s = opaque;
    CHECK(s && out && offset >= 0 && offset < s->length);
    CHECK(len > 0 && len <= s->length - offset);
    ++s->calls;
    if (s->fault == ERROR_READ) return -1;
    if (s->fault == SHORT_EOF) return 0;
    if (s->fault == OVERSIZED) return len + 1;
    if (s->chunk && len > s->chunk) len = s->chunk;
    if (s->file) {
        CHECK(fseek(s->file, (long)offset, SEEK_SET) == 0);
        CHECK(fread(out, 1, (size_t)len, s->file) == (size_t)len);
    } else {
        memset(out, 0, (size_t)len);
    }
    s->bytes += len;
    return len;
}

static void invalid_inputs(void) {
    cv_close(NULL);
    CHECK(cv_next(NULL) < 0 && cv_seek(NULL, 0) < 0);
    CHECK(!cv_data(NULL) && !cv_len(NULL) && !cv_width(NULL) && !cv_height(NULL));
    CHECK(!cv_has_audio(NULL) && cv_duration_us(NULL) < 0 && cv_pts_us(NULL) < 0);
    CHECK(!cv_open_io(64, NULL, NULL));
    const int64_t invalid[] = {INT64_MIN, -1, 0, 1, 7, MAX_BYTES + 1, INT64_MAX};
    for (size_t i = 0; i < COUNT(invalid); ++i) {
        Source s = { .length = invalid[i] };
        CHECK(!cv_open_io(s.length, file_read_at, &s));
        CHECK(s.calls == 0);
    }
    const int64_t valid[] = {8, 64, MAX_BYTES};
    for (size_t i = 0; i < COUNT(valid); ++i) {
        for (int fault = NORMAL; fault <= OVERSIZED; ++fault) {
            Source s = { .length = valid[i], .fault = fault };
            CHECK(!cv_open_io(s.length, file_read_at, &s));
            CHECK(s.calls > 0);
        }
    }
}

/* Use the largest fixture so the open probe cannot buffer the entire movie.
 * A failed read must not be mistaken for a clean end or a successful restart. */
static void playback_failures(Source src) {
    CHECK(src.length > 65536);
    src.chunk = 4093;
    for (int fault = ERROR_READ; fault <= OVERSIZED; ++fault) {
        src.fault = NORMAL;
        CvDecoder *d = cv_open_io(src.length, file_read_at, &src);
        CHECK(d);
        const int64_t opened = src.calls;
        src.fault = fault;
        int status = CV_AGAIN;
        for (int i = 0; i < 3000 && status > 0; ++i) status = cv_next(d);
        CHECK(src.calls > opened && status < 0);
        CHECK(!cv_len(d) && !cv_data(d));
        CHECK(cv_seek(d, 0) < 0);
        src.fault = NORMAL;
        CHECK(cv_seek(d, 0) == 0);
        for (int i = 0; i < 3000; ++i) {
            status = cv_next(d);
            CHECK(status == CV_AUDIO || status == CV_VIDEO || status == CV_AGAIN);
            if (status == CV_VIDEO) break;
        }
        CHECK(status == CV_VIDEO && cv_pts_us(d) == 0 && cv_len(d) == 320 * 180 * 4);
        cv_close(d);
    }
}

typedef char Digest[65];
static struct AVSHA *sha(void) {
    struct AVSHA *ctx = av_sha_alloc();
    CHECK(ctx && av_sha_init(ctx, 256) == 0);
    return ctx;
}

static void sha_finish_hex(struct AVSHA *ctx, Digest out) {
    static const char hex[] = "0123456789abcdef";
    uint8_t digest[32];
    av_sha_final(ctx, digest);
    for (size_t i = 0; i < sizeof(digest); i++) {
        out[i * 2] = hex[digest[i] >> 4];
        out[i * 2 + 1] = hex[digest[i] & 15];
    }
    out[64] = 0;
    av_free(ctx);
}

typedef struct {
    Digest video, audio, frames[60];
    int64_t pts[60];
    int samples;
} Reference;

static void run_session(CvDecoder *d, int fps, Reference *original) {
    CHECK(fps > 0 && fps <= (int)COUNT(original->frames) / 4);
    int64_t start = target < 0 ? 0 : target;
    int index = (int)(start * fps / 1000000);
    int v = 0, a = 0;
    int64_t first = -1, last = -1, first_audio = -1, last_audio = -1, end_audio = -1;
    double peak = 0;
    Digest first_rgba = {0};
    if (target >= 0) CHECK(cv_seek(d, target) == 0);
    CHECK(!cv_data(d) && !cv_len(d));
    struct AVSHA *video = sha(), *audio = sha();
    for (int steps = 0;; ++steps) {
        CHECK(steps < 3000);
        int status = cv_next(d);
        const uint8_t *data = cv_data(d);
        uint32_t len = cv_len(d);
        if (status == CV_END || status == CV_AGAIN) {
            CHECK(!data && !len);
            if (status == CV_END) break;
            continue;
        }
        CHECK(status == CV_VIDEO || status == CV_AUDIO);
        int64_t pts = cv_pts_us(d);
        CHECK(data && len && pts >= start);
        if (status == CV_VIDEO) {
            CHECK(cv_width(d) == 320 && cv_height(d) == 180 && len == 320 * 180 * 4);
            CHECK(pts > last && index + v < 4 * fps);
            int64_t nominal = ((int64_t)(index + v) * 1000000 + fps / 2) / fps;
            CHECK(llabs(pts - (nominal < start ? start : nominal)) <= 10000);
            if (!v) first = pts;
            last = pts;
            av_sha_update(video, data, len);
            /* A covering frame starts before the seek target. Check its actual
             * pixels and every remaining frame against uninterrupted playback. */
            struct AVSHA *frame = sha();
            Digest rgba;
            av_sha_update(frame, data, len);
            sha_finish_hex(frame, rgba);
            if (!v) memcpy(first_rgba, rgba, sizeof(rgba));
            if (target < 0) {
                memcpy(original->frames[v], rgba, sizeof(rgba));
                original->pts[v] = pts;
            } else {
                CHECK(!strcmp(original->frames[index + v], rgba));
                int64_t expected = original->pts[index + v];
                CHECK(pts == (expected < start ? start : expected));
            }
            ++v;
        } else {
            CHECK(cv_has_audio(d) && len % 8 == 0 && len <= 48000 * 4 * 8);
            CHECK(pts >= last_audio);
            if (!a) first_audio = pts;
            last_audio = pts;
            int samples = (int)(len / 8);
            end_audio = pts + ((int64_t)samples * 1000000 + 24000) / 48000;
            for (uint32_t i = 0; i < len; i += sizeof(float)) {
                float sample;
                memcpy(&sample, data + i, sizeof(sample));
                CHECK(isfinite(sample) && fabs(sample) <= 1);
                if (fabs(sample) > peak) peak = fabs(sample);
            }
            if (pcm_dump) CHECK(fwrite(data, 1, len, pcm_dump) == len);
            av_sha_update(audio, data, len);
            a += samples;
        }
    }
    CHECK(cv_next(d) == CV_END && !cv_data(d) && !cv_len(d));
    CHECK(v == 4 * fps - index && first <= start + 10000);
    if (target < 0) CHECK(strcmp(original->frames[0], original->frames[v - 1]));
    if (cv_has_audio(d)) {
        /* Matroska start offset and codec padding can differ by one AAC
         * packet at 44.1 kHz. Count stereo frames, not codec packets. */
        int expected = (int)((4000000 - start) * 48000 / 1000000);
        CHECK(abs(a - expected) <= 1115 && a > 0 && peak > 0.01);
        /* After a seek allow at most one 48 kHz sample of rounding. */
        CHECK(first_audio <= start + (start ? 21 : 10000));
        CHECK(llabs(end_audio - 4000000) <= 24000);
    } else CHECK(a == 0);
    Digest video_sha, audio_sha;
    sha_finish_hex(video, video_sha);
    sha_finish_hex(audio, audio_sha);
    if (target < 0) {
        memcpy(original->video, video_sha, sizeof(video_sha));
        memcpy(original->audio, audio_sha, sizeof(audio_sha));
        original->samples = a;
    } else if (target == 0) {
        CHECK(a == original->samples && !strcmp(original->video, video_sha));
        CHECK(!strcmp(original->audio, audio_sha));
    }
    printf("{\"offset\":%" PRId64 ",\"v\":%d,\"a\":%d,\"firstFrame\":%" PRId64
           ",\"lastFrame\":%" PRId64, target, v, a, first, last);
    if (a) printf(",\"firstAudio\":%" PRId64 ",\"endAudio\":%" PRId64, first_audio, end_audio);
    else printf(",\"firstAudio\":null,\"endAudio\":null");
    printf(",\"maxAudio\":%.17g,\"firstRgba\":\"%s\",\"videoSha\":\"%s\",\"audioSha\":\"%s\"}",
           peak, first_rgba, video_sha, audio_sha);
}

static void run_clip(const char *root, int fps, int has_audio) {
    char path[4096];
    int n = snprintf(path, sizeof(path), "%s/%s", root, clip);
    CHECK(n > 0 && (size_t)n < sizeof(path));
    FILE *file = fopen(path, "rb");
    CHECK(file && fseek(file, 0, SEEK_END) == 0);
    Source src = { .file = file, .length = ftell(file) };
    CHECK(src.length >= 8 && src.length <= MAX_BYTES);
    CHECK(fseek(file, 0, SEEK_SET) == 0);
    struct AVSHA *contents = sha();
    uint8_t buffer[8192];
    size_t got;
    while ((got = fread(buffer, 1, sizeof(buffer), file))) av_sha_update(contents, buffer, got);
    CHECK(feof(file) && !ferror(file) && ftell(file) == src.length);
    Digest hash;
    sha_finish_hex(contents, hash);
    if (!strcmp(clip, "part2.mp4")) playback_failures(src);
    CvDecoder *d = cv_open_io(src.length, file_read_at, &src);
    CHECK(d);
    int actual_audio = cv_has_audio(d);
    CHECK(actual_audio == has_audio);
    int64_t duration = cv_duration_us(d);
    CHECK(duration >= 4000000 && duration < 4020000);
    const int64_t invalid[] = {INT64_MIN, -1, duration, 86400000001LL, INT64_MAX};
    const int64_t opened = src.calls;
    for (size_t i = 0; i < COUNT(invalid); ++i) CHECK(cv_seek(d, invalid[i]) < 0);
    CHECK(src.calls == opened);
    printf("{\"file\":\"%s\",\"sha256\":\"%s\",\"bytes\":%" PRId64 ",\"duration\":%" PRId64
           ",\"audio\":%d,\"tests\":[", clip, hash, src.length, duration, actual_audio);
    const int64_t offsets[] = {-1, 1765000, 440000, 3975000, 0};
    Reference original = {0};
    for (size_t i = 0; i < COUNT(offsets); ++i) {
        if (i) putchar(',');
        target = offsets[i];
        run_session(d, fps, &original);
    }
    cv_close(d);
    CHECK(fclose(file) == 0);
    printf("],\"io\":%" PRId64 "}", src.bytes);
}

int main(int argc, char **argv) {
    if (argc != 2 && argc != 3) {
        fprintf(stderr, "usage: %s FIXTURE_DIRECTORY [NEW_PCM_FILE]\n", argv[0]);
        return EXIT_FAILURE;
    }
    _Static_assert(sizeof(float) == 4, "expected float32 PCM");
    const struct { const char *name; int fps, audio; } cases[] = {
        {"avc-video.mp4", 15, 0}, {"avc.mp4", 15, 1}, {"low-fps.mp4", 2, 0},
        {"part2.mp4", 15, 1}, {"vp8.mkv", 15, 1}, {"vp9.webm", 15, 1},
    };
    if (argc == 3) {
        const uint16_t marker = 1;
        CHECK(*(const unsigned char *)&marker == 1);
        pcm_dump = fopen(argv[2], "wbx");
        CHECK(pcm_dump);
    }
    invalid_inputs();
    putchar('[');
    for (size_t i = 0; i < COUNT(cases); ++i) {
        if (i) putchar(',');
        clip = cases[i].name;
        target = -1;
        run_clip(argv[1], cases[i].fps, cases[i].audio);
    }
    if (pcm_dump) CHECK(fclose(pcm_dump) == 0);
    puts("]");
    return EXIT_SUCCESS;
}
