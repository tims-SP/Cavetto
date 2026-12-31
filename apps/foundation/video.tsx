// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { Show } from "solid-js";
import { start, Heading, Action, theme } from "./app.tsx";
import { WorkList } from "./work-list.tsx";
import { MediaFeedback, MediaImport, RemoveItem } from "./media-workspace.tsx";
import { createCursor, createImportCursor, createRemoval } from "./media-selection.ts";
import { registerMessages, t } from "./i18n.ts";

interface VideoItem {
  id: string;
  name: string;
  title: string;
}

interface VideoState {
  playlist: VideoItem[];
  available?: string[];
  recentImport?: string;
  current?: string | null;
  position: number;
  playing: boolean;
  opening?: boolean;
  pausing?: boolean;
  seeking?: boolean;
  playback?: "local" | "browser" | "unsupported";
  surface?: boolean;
  unavailable_reason?: string;
  subtitle_capable?: boolean;
  subtitle_invalid?: boolean;
  audio_missing?: boolean;
  caption?: string | null;
  subtitle_files?: string[];
  subtitle_loaded?: boolean;
  status?: string;
  receipt?: Record<string, unknown> | null;
}

start<VideoState>({ playlist: [], available: [], current: null, position: 0, playing: false }, (state, request) => {
  const files = createImportCursor(() => state().available, () => state().playlist, () => state().recentImport);
  const playlist = createCursor(() => state().playlist, video => video.id, () => state().current);
  const candidate = playlist.item;
  const current = () => state().playlist.find(video => video.id === state().current);
  const captions = createCursor(() => state().subtitle_files ?? [], file => file);
  const removal = createRemoval(candidate, id => request("video_remove", { id }));
  const canPlay = () => state().playback === "local" || state().playback === "browser";
  const transition = () => state().seeking ? t("Seeking…")
    : state().pausing ? t("Pausing…") : state().opening ? t("Opening…") : "";
  // Home scans are bounded. A missing listing is a hint, never a reason
  // to disable Play or discard the checkpoint for this path.
  const unlisted = () => {
    const video = current();
    const { available, playing, playback, surface } = state();
    return !!video && canPlay() && !playing && !transition() && !(playback === "local" && surface)
      && available?.includes(video.name) === false;
  };
  // Round once to tenths so adding ten seconds preserves the displayed
  // fraction even at half-tenth frame boundaries (6.15s and 16.15s).
  const clock = () => (Math.round(state().position * 10) / 10).toFixed(1);
  const playbackStatus = () => canPlay()
    ? transition() || (state().playing ? t("Playing") : t("Paused"))
    : state().unavailable_reason || t("Playback unavailable on this host");
  function importVideo() {
    const path = files.item();
    if (!path) return;
    removal.cancel();
    playlist.follow();
    request("video_import", { path });
  }
  function move(step: -1 | 1) {
    removal.cancel();
    playlist.move(step);
  }
  function switchVideo(step: -1 | 1) {
    removal.cancel();
    playlist.pin();
    if (step === 1) request("video_next");
    else request("video_previous");
  }
  function loadCaptions() {
    const path = captions.item();
    if (path) request("video_subtitle_file", { path });
  }
  function choose(entry: VideoItem) {
    removal.cancel();
    playlist.pin(entry);
  }
  return (
    <column id="video" gap={10} width="full" minWidth={0} flexShrink={0}>
      <row align="center" justify="between" flexWrap={true} gap={8}>
        <Heading>Video player</Heading>
        <label id="video-count" color={theme().muted} fontSize={14}>
          {t("Playlist · {count}", { count: playlist.count() })}
        </label>
      </row>
      <row id="video-desk" gap={18} minWidth={0} align="start" flexWrap={true}>
        <Show when={current()}>
          <column width={392} flexGrow={4} flexShrink={1} minWidth={236} gap={10}>
            {/* The painted input check requires transport and details to be consecutive siblings. */}
            <row id="video-transport" flexWrap={true} align="center" gap={8}>
              <Show when={canPlay() && transition()}>
                <label width={78} color={theme().muted}>{transition()}</label>
              </Show>
              <Show when={canPlay() && !transition() && !state().playing}>
                <Action id="video-play" primary onClick={() => request("video_play")}>Play</Action>
              </Show>
              <Show when={canPlay() && !transition() && state().playing}>
                <Action id="video-pause" primary onClick={() => request("video_pause")}>Pause</Action>
              </Show>
              <Show when={state().position > 0}>
                <Action id="video-back" disabled={!!transition()}
                  onClick={() => request("video_seek", { position: Math.max(0, state().position - 10) })}>Back 10s</Action>
              </Show>
              <Show when={state().position < 86400}>
                <Action id="video-forward" disabled={!!transition()}
                  onClick={() => request("video_seek", { position: Math.min(86400, state().position + 10) })}>Forward 10s</Action>
              </Show>
              <Show when={playlist.count() > 1}>
                <Action id="video-playlist-previous" onClick={() => switchVideo(-1)}>Previous video</Action>
                <Action id="video-playlist-next" onClick={() => switchVideo(1)}>Next video</Action>
              </Show>
            </row>
            {/* Keep the clock beside multiline cues when space permits. Both
                remain direct children for the host’s painted input check. */}
            <row id="video-details" gap={8} minWidth={0} align="start" flexWrap={true}>
              <Show when={canPlay() && state().surface}>
                <media_surface id="video-output" surfaceId="video-output" width="full" minWidth="full" maxWidth="full"
                  aspectRatio={16 / 9} minHeight={144} maxHeight={360} flexShrink={0} background="#08080A" />
              </Show>
              <label id="video-position" width={canPlay() ? 180 : "full"} color={theme().ink} fontWeight="medium" fontSize={18}>
                {t("{time}s · {status}", { time: clock(), status: playbackStatus() })}
              </label>
              <Show when={canPlay() && state().surface && state().caption}>
                <label id="video-caption-text" width={220} minWidth={0} flexGrow={1} color={theme().ink}>
                  {state().caption}
                </label>
              </Show>
              <label id="video-current" width="full" fontWeight="semibold" fontSize={20} color={theme().ink}>
                {t("Current · {name}", { name: current()?.name ?? "" })}
              </label>
              <Show when={unlisted()}>
                <label id="video-source-help" width="full" role="status" color={theme().warn} fontSize={14}>
                  {t("If the video moved, put it back at the path above in Cavetto Home and press Play. Keep this entry to retain your position and subtitles.")}
                </label>
              </Show>
              <Show when={canPlay() && !state().surface}>
                <label id="video-device" color={theme().muted} fontSize={14}>
                  {t("Leaving this page saves the position and stops playback.")}
                </label>
              </Show>
              <Show when={canPlay() && state().surface && state().audio_missing}>
                <label id="video-audio-unavailable" color={theme().muted}>{t("No audio output available. Reconnect your audio device and reopen this video.")}</label>
              </Show>
            </row>
          </column>
        </Show>
        <column width={270} flexGrow={1} flexShrink={1} minWidth={214} radius={12}
          padding={14} gap={12} background={theme().group}>
          <MediaImport id="video" candidates={files} available={!!state().available?.length} onImport={importVideo} />
          <Show when={unlisted() && !state().receipt} fallback={
            <MediaFeedback id="video" status={state().status} receipt={state().receipt} />
          }>
            <label id="video-status" width="full" role="status" color={theme().muted} fontSize={13}>
              {state().status || t("Current video not listed.")}
            </label>
          </Show>
          <panel height={1} width="full" background={theme().line} />
          <Show when={candidate()} fallback={
            <label id="video-empty" color={theme().muted}>{t("No videos in the playlist.")}</label>
          }>
            <Heading level={3}>Playlist</Heading>
            <Show when={playlist.count() > 1}>
              <WorkList id="video" items={state().playlist} selected={candidate()}
                title={(entry: VideoItem) => entry.name} placeholder={t("Search videos")} onPick={choose} />
              <row flexWrap={true} gap={6}>
                <Action id="video-prev" compact onClick={() => move(-1)}>Previous item</Action>
                <Action id="video-next" compact onClick={() => move(1)}>Next item</Action>
              </row>
            </Show>
            <label id="video-title" color={theme().muted} fontSize={14}>
              {t("In playlist · {name}", { name: candidate()?.name ?? "" })}
            </label>
            <Show when={candidate()?.id !== state().current}>
              <Action id="video-select" primary onClick={() => request("video_select", { id: candidate()?.id })}>Select video</Action>
            </Show>
            <RemoveItem id="video" removal={removal} label={t("Remove from playlist")}
              warning={t("Remove {name} from the playlist? This clears its saved position and subtitles. The file in Home stays.", { name: candidate()?.name ?? "" })} />
          </Show>
          <Show when={current() && canPlay() && state().subtitle_capable === true}>
            <column gap={9} minWidth={0}>
              <panel height={1} width="full" background={theme().line} />
              <Heading id="video-subtitle-target" level={3}>
                {t("Subtitles for {name}", { name: current()?.name ?? "" })}
              </Heading>
              <label id="video-subtitle-state" color={theme().muted} fontSize={14}>
                {state().subtitle_invalid ? t("Saved subtitles cannot be displayed. Replace or clear this track.")
                  : state().subtitle_loaded ? t("Subtitles loaded") : captions.item()
                  ? t("Load a subtitle file for the current video.") : t("Add a local SRT or VTT file to Home for subtitles.")}
              </label>
              <Show when={captions.item()}>
                <label id="video-caption-file" color={theme().ink}>
                  {t("File to load · {file}", { file: captions.item() ?? "" })}
                </label>
              </Show>
              <Show when={captions.count() > 1}>
                <WorkList id="caption" items={state().subtitle_files ?? []} selected={captions.item()}
                  title={(file: string) => file} fullTitles={true} placeholder={t("Search subtitles")}
                  onPick={(file: string) => captions.pin(file)} />
              </Show>
              <Show when={captions.item() || state().subtitle_loaded}>
                <row flexWrap={true} gap={8}>
                  <Show when={captions.count() > 1}>
                    <Action id="video-caption-prev" compact onClick={() => captions.move(-1)}>Previous subtitle</Action>
                    <Action id="video-caption-next" compact onClick={() => captions.move(1)}>Next subtitle</Action>
                  </Show>
                  <Show when={captions.item()}>
                    <Action id="video-subtitle" onClick={loadCaptions}>
                      {state().subtitle_loaded ? t("Replace subtitles") : t("Load subtitles")}
                    </Action>
                  </Show>
                  <Show when={state().subtitle_loaded}>
                    <Action id="video-clear-subtitle" onClick={() => request("video_subtitle_clear")}>Clear subtitles</Action>
                  </Show>
                </row>
              </Show>
            </column>
          </Show>
        </column>
      </row>
    </column>
  );
});

registerMessages("zh-CN", {
  "Seeking…": "正在跳转…",
  "Pausing…": "正在暂停…",
  "Opening…": "正在打开…",
  "Playing": "播放中",
  "Paused": "已暂停",
  "Playback unavailable on this host": "此主机上无法播放",
  "Video player": "视频播放器",
  "Playlist · {count}": "播放列表 · {count}",
  "Play": "播放",
  "Pause": "暂停",
  "Back 10s": "后退 10 秒",
  "Forward 10s": "前进 10 秒",
  "Previous video": "上一个视频",
  "Next video": "下一个视频",
  "{time}s · {status}": "{time} 秒 · {status}",
  "Current · {name}": "当前 · {name}",
  "If the video moved, put it back at the path above in Cavetto Home and press Play. Keep this entry to retain your position and subtitles.": "如果视频已移动，请将其放回 Cavetto Home 中的上述路径，然后按播放。保留此条目以保留播放位置和字幕。",
  "Leaving this page saves the position and stops playback.": "离开此页面会保存播放位置并停止播放。",
  "No audio output available. Reconnect your audio device and reopen this video.": "没有可用的音频输出。请重新连接音频设备并重新打开此视频。",
  "Current video not listed.": "当前视频未列出。",
  "No videos in the playlist.": "播放列表中没有视频。",
  "Playlist": "播放列表",
  "Search videos": "搜索视频",
  "Previous item": "上一项",
  "Next item": "下一项",
  "In playlist · {name}": "在播放列表中 · {name}",
  "Select video": "选择视频",
  "Remove from playlist": "从播放列表移除",
  "Remove {name} from the playlist? This clears its saved position and subtitles. The file in Home stays.": "从播放列表移除 {name}？这会清除其保存的播放位置和字幕。Home 中的文件会保留。",
  "Subtitles for {name}": "{name} 的字幕",
  "Saved subtitles cannot be displayed. Replace or clear this track.": "无法显示已保存的字幕。请替换或清除此字幕轨。",
  "Subtitles loaded": "字幕已加载",
  "Load a subtitle file for the current video.": "为当前视频加载字幕文件。",
  "Add a local SRT or VTT file to Home for subtitles.": "在 Home 中添加本地 SRT 或 VTT 文件作为字幕。",
  "File to load · {file}": "要加载的文件 · {file}",
  "Search subtitles": "搜索字幕",
  "Previous subtitle": "上一条字幕",
  "Next subtitle": "下一条字幕",
  "Replace subtitles": "替换字幕",
  "Load subtitles": "加载字幕",
  "Clear subtitles": "清除字幕",
});
