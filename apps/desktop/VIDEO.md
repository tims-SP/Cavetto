# Cavetto video player

From the repository root, prepare the pinned GPUI checkout and install mpv on your PATH. The player uses mpv's Unix descriptor interface. It has been exercised on Linux with mpv 0.40. A session opens a separate native video window. The desktop owns the queue and controls.

```sh
python3 tools/prepare_gpui_source.py --fetch --profile android
cargo run --locked -p cavetto-desktop -- /path/to/private-state /path/to/library video
```

Choose disjoint state and library directories. The desktop stores its private data under the first directory. The second is your selected media library. The source preparation profile matches the workspace lockfile.

## Play a file

- Choose **Play** beside an MP4, M4V, MOV, MKV, WebM, AVI, OGV, MPEG or MPG file. **Refresh** discovers newly added files. File Manager can send a library selection to Video. **Stage** sends a file reference to the staging board.
- **Queue** adds a unique library item to the playlist. Use **Move up**, **Remove** and **Play queue** to arrange and start up to 100 items. Natural completion advances the queue. Closing or stopping playback preserves the entry.
- Click the progress bar to seek, or use the transport controls to pause, resume, move ten seconds, restart, switch fullscreen or stop. Speed ranges from 0.5× to 2×. The native window also supports mpv's timeline. Local positions are keyed by relative path, checkpointed every five seconds and saved on stop. A completed file starts from the beginning next time. On opening a file, changes in its size or modification time invalidate the previous position.
- **Audio** and **Subtitles** cycle available tracks. Select an audio output by its device description. The active backend is reported separately from the requested device. Mixer and hardware availability depend on the host. A machine without an output device can play video silently.
- Select a local SRT or WebVTT subtitle while playing, or enter a subtitle URL and choose **Add subtitles**. Text must be UTF-8 and at most 512 KiB. Subtitles are sent through the private control socket as in-memory data. The media process does not automatically search sibling files.
- To use a subtitle from an authorized WebDAV collection, start playback, open **File manager**, choose **WebDAV**, select an SRT or WebVTT file and click **Send subtitles to Video**. The server must supply a strong ETag. Each click permits one conditional read of up to 512 KiB. Files keeps the credentials and sends the bytes directly to the selected playback session without saving a copy. Changing sessions invalidates a pending delivery.

## Public HTTPS and Cast

Enter a direct HTTPS URL and choose **Open video**. The player downloads a single MP4, Matroska or WebM file into a temporary file before starting mpv. The limit is 512 MiB with a two-minute request timeout. **Cancel request** discards the result and stops the transfer at the next read boundary. Normal session cleanup deletes the temporary file. URLs and downloaded videos are session-only. Live playlists, authenticated URLs and DRM are outside this player.

HTTPS uses public domain names on port 443. Credentials, fragments, redirects and private addresses are rejected. Direct requests pin the resolved endpoints. An explicitly configured `HTTPS_PROXY` or `https_proxy` is trusted to resolve and enforce its upstream policy, subject to `NO_PROXY`.

For Google Cast, install PyChromecast 14 in a Python environment whose `python3` is on PATH. The optional helper runs in Python isolated mode. On a network where discovery is permitted, select **Find Cast devices**. Enter a public, query-free HTTPS MP4 URL and choose its intended receiver. This sends the URL to the receiver, which fetches it independently. No local files are served to the LAN. Select **status** to refresh playback state, **forward** for ten seconds, or use **play**, **pause** and **stop**. Each control reconnects to the discovered UUID and checks the active content before acting. A timeout can leave the actual outcome unknown. Check the receiver before retrying. Closing the desktop does not stop independent receiver playback.

## Verification

```sh
cargo test --locked -p cavetto-desktop remote::tests -- --skip public_video_loads
cargo test --locked -p cavetto-desktop real_av_seek_captions_speed_and_completion -- --ignored
cargo test --locked -p cavetto-desktop public_video_loads_in_mpv_and_download_is_removed -- --ignored
cargo test --locked -p cavetto-desktop webdav_subtitle_is_read_once
```

The second command requires FFmpeg and mpv. It generates an audiovisual file, runs actual decoding with null outputs, checks seek, pause, subtitle content, speed and end of playback. The third command requires mpv and downloads the MDN public flower clip. The fourth tests conditional reads against a loopback WebDAV fixture and verifies that the same request cannot be reused. These tests do not establish physical display, speaker output or reception by a Cast device.

For the Linux UI check, use a test desktop with Xvfb, xdotool, ImageMagick, FFmpeg and mpv. Run `cargo build --locked -p cavetto-desktop` followed by `python3 apps/desktop/tests/video.py target/debug/cavetto-desktop`. The script starts its own X display, creates two short files, sends real pointer input and reads back the mpv window and persisted queue across two launches. It pauses and seeks, then sends a caption from a local WebDAV test server through File manager and checks the paused frame for rendered subtitles. It sets the SDL audio driver to dummy for software testing. Other installed sound backends may play the test tone.
