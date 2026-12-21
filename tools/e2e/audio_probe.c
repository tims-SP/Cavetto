/* Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
 * Exercise the public C ABI of the statically linked native media archive.
 * Only run from run-linux-audio.py with its isolated software PCM. */
#include "audio.h"
#include <stdlib.h>
#include <stdio.h>

static int supply(CvAudio *audio, int frames, float left, float right) {
    float pcm[4800 * 2];
    for (int i = 0; i < frames; ++i) {
        pcm[i * 2] = left;
        pcm[i * 2 + 1] = right;
    }
    return cv_audio_push(audio, pcm, frames) == frames;
}

/* Wait for the FIFO observer to acknowledge the actual samples, including
 * the last period sent to ALSA. No assumption about the device latency. */
static int play(CvAudio *audio, int receipt) {
    return cv_audio_play(audio) == 0 && getchar() == receipt &&
           cv_audio_queued(audio) == 0 && cv_audio_pause(audio) == 0;
}

int main(void) {
    const char *config = getenv("ALSA_CONFIG_PATH");
    const char *test = getenv("CAVETTO_PRIVATE_ALSA_PROBE");
    if (!config || !test) return 2;
    CvAudio *audio = cv_audio_open();
    if (!audio) return 3;
    int passed = supply(audio, 4800, 0.125f, -0.375f) && play(audio, 'A') &&
                 supply(audio, 2048, 0.75f, -0.75f) && cv_audio_flush(audio) == 0 &&
                 cv_audio_queued(audio) == 0 &&
                 supply(audio, 2400, -0.25f, 0.5f) && play(audio, 'B');
    cv_audio_close(audio);
    return passed ? 0 : 4;
}
