// One host-owned surface for video.playback@1. The application gets a
// playback state, never a browser object, byte buffer, path or decoder URL.
import { staticAvailable, staticDecoder } from "./cavetto-video-static.js";

export const CAPTION_LIMIT = 512 * 1024;
export const CAPTION_EXTENSIONS = ["srt", "vtt"];
export const VIDEO_LIMIT = 512 * 1024 * 1024;
export const VIDEO_EXTENSIONS = ["mp4", "webm", "mkv"];
const formats = {mp4:"video/mp4", webm:"video/webm", mkv:"video/x-matroska"};
const seconds = value => Number.isFinite(value) && value >= 0 && value <= 86400;
const invalidCaption = "Choose UTF-8 SRT or WebVTT subtitles up to 512 KiB with timed text.";
const unsupported = "UNSUPPORTED_CAPABILITY · Video playback is unavailable in this browser";
const failed = "Cannot play this video. Check the file and decoder support.";
const US = 1000000;

// Rune uses window-logical units. Never size a video to just the visible
// portion of its panel: scrolling clips the image without rescaling it.
function placeVideo(plane, frame, generation, owner) {
  const {snapshot, canvas} = frame;
  const slots = snapshot?.mediaSlots?.filter(slot =>
    slot.surface === owner && slot.surfaceId === "video-output" &&
    Math.floor(slot.node / 2 ** 32) === owner);
  if (!canvas || generation !== snapshot?.generation || slots?.length !== 1) return false;
  const {bounds, clip} = slots[0];
  const valid = rect => rect?.coordinateSpace === "window-logical" &&
    [rect.x, rect.y, rect.width, rect.height].every(Number.isFinite) && rect.width > 0 && rect.height > 0;
  if (!valid(bounds) || !valid(clip)) return false;
  const left = Math.max(0, clip.x - bounds.x);
  const top = Math.max(0, clip.y - bounds.y);
  const right = Math.max(0, bounds.x + bounds.width - (clip.x + clip.width));
  const bottom = Math.max(0, bounds.y + bounds.height - (clip.y + clip.height));
  if (left + right >= bounds.width || top + bottom >= bounds.height) return false;
  Object.assign(plane.style, {
    left:(canvas.left + bounds.x) + "px", top:(canvas.top + bounds.y) + "px",
    width:bounds.width + "px", height:bounds.height + "px",
    clipPath:"inset(" + [top, right, bottom, left].map(x => x + "px").join(" ") + ")",
  });
  return true;
}

function makePlane(engine) {
  const plane = document.createElement("div");
  plane.inert = true;
  plane.setAttribute("aria-hidden", "true");
  Object.assign(plane.style, {position:"fixed", pointerEvents:"none", zIndex:"1", overflow:"hidden",
    background:"#08080a"});
  const canvas = document.createElement("canvas");
  canvas.dataset.cavettoVideo = engine;
  Object.assign(canvas.style, {display:"block", width:"100%", height:"100%", objectFit:"contain"});
  const text = document.createElement("div");
  text.setAttribute("data-cavetto-captions", "");
  Object.assign(text.style, {position:"absolute", left:"50%", bottom:"5%", transform:"translateX(-50%)",
    boxSizing:"border-box", maxWidth:"93%", maxHeight:"90%", whiteSpace:"pre-line", overflow:"hidden",
    overflowWrap:"anywhere", padding:"2px 6px", color:"white", backgroundColor:"rgba(0,0,0,.8)",
    textAlign:"center", font:'500 16px/1.25 system-ui, "Cavetto Caption Han", sans-serif'});
  text.hidden = true;
  plane.append(canvas, text);
  return {plane, canvas, text};
}

// Detached output can lose its clock and MediaSession. A failed observation
// or release must not prevent checkpointing and retiring the other resources.
function optionalOutput(step) {
  try { return step(); } catch { return undefined; }
}

// Keep the native browser decoder as an explicit alternative for a kit built
// without the reactor. Both engines present frames into the same clipped
// canvas. A native video layer above Rune would also cover modal controls.
function browserDecoder(canvas, sink) {
  const ctx = canvas.getContext("2d");
  if (!ctx) throw Error(failed);
  const video = document.createElement("video");
  const lifetime = new AbortController();
  let url, callback, paintRequest, playRequest, presented = 0, framesBeforeSeek;
  let awaitingSeek = false, restoring = false, frameSeen = false, loaded = false;
  let mutedForSeek = false, endSeek, seekTarget, retrySeekPaint;
  video.disableRemotePlayback = true;
  video.disablePictureInPicture = true;
  video.playsInline = true;
  video.tabIndex = -1;
  video.inert = true;
  Object.assign(video.style, {position:"absolute", width:"1px", height:"1px", left:"0", top:"0", opacity:"0"});
  canvas.parentElement.appendChild(video);

  function observe() {
    if (callback != null || (awaitingSeek && presented) || lifetime.signal.aborted) return;
    const handle = video.requestVideoFrameCallback((_, metadata) => {
      // A queued notification can outlive cancellation and its media time.
      if (lifetime.signal.aborted || callback !== handle) return;
      callback = null;
      if (metadata.presentedFrames && !video.paused && Number.isFinite(metadata.mediaTime)) {
        frameSeen = true;
        paint();
      }
      if (!video.paused && !video.ended) observe();
    });
    callback = handle;
  }
  function unobserve() {
    const frame = callback, paint = paintRequest;
    paintRequest = callback = null;
    if (frame != null) optionalOutput(() => video.cancelVideoFrameCallback(frame));
    if (paint != null) optionalOutput(() => cancelAnimationFrame(paint));
  }
  function seekTo(target) {
    unobserve();
    awaitingSeek = true;
    seekTarget = Math.round(target * US);
    retrySeekPaint = true;
    framesBeforeSeek = presented;
    // A playing element can resume its audio before the new canvas picture.
    if (presented && !video.paused && !video.muted) video.muted = mutedForSeek = true;
    video.currentTime = target;
    // On cold restore, seeked and even HAVE_ENOUGH_DATA can precede
    // the first drawable picture. Observe this seek from the start.
    if (!presented) {
      frameSeen = false;
      observe();
    }
  }
  function nextPaint(run) {
    const handle = requestAnimationFrame(() => {
      if (lifetime.signal.aborted || paintRequest !== handle) return;
      paintRequest = null;
      run();
    });
    paintRequest = handle;
  }
  function schedulePaint() {
    if (restoring || awaitingSeek || !frameSeen || paintRequest != null || (!presented && !loaded)) return;
    const before = presented;
    const ready = () => {
      if (presented === before && (!video.ended || endSeek) && (before > 0 || !video.paused)) paint();
    };
    // seeked can run just before animation callbacks, while drawImage still
    // sees the old picture. Give the compositor a full turn to replace it.
    // A frame notification can win this race, but is optional when paused.
    if (before) nextPaint(() => nextPaint(ready));
    else nextPaint(ready);
  }
  function paint() {
    // A zero frame can arrive before loadedmetadata tells us whether
    // the saved offset is playable. Never expose it as a restored frame.
    if (lifetime.signal.aborted || restoring || awaitingSeek || !frameSeen) return;
    // The callback marks a drawable picture. Its PTS can precede a seek,
    // resume or cue by seconds when the same picture is held on screen.
    const time = video.currentTime;
    const width = video.videoWidth, height = video.videoHeight;
    if (!video.seeking && video.readyState >= 2 && width && height && Number.isFinite(time)) {
      try {
        // seeked advances the clock before some compositors replace the
        // picture. When exposed, check its interval, including held frames.
        if (seekTarget !== undefined) {
          const frame = optionalOutput(() => new VideoFrame(video));
          if (frame) {
            const {timestamp, duration} = frame;
            frame.close();
            if (endSeek && duration > 0 && timestamp + duration < Math.round(video.duration * US)) {
              sink.failed("No playable video frame at this position.");
              return;
            }
            const clock = Math.round(time * US);
            if (!endSeek && Number.isSafeInteger(timestamp) &&
                (timestamp > Math.max(clock, seekTarget) ||
                 (duration > 0 && timestamp + duration <= Math.min(clock, seekTarget)))) {
              // Allow one more compositor turn for a late picture. In a
              // timeline gap, polling a paused element cannot produce a
              // new frame. A running element still has its frame callback
              // and the controller's seek deadline.
              if (retrySeekPaint) {
                retrySeekPaint = false;
                schedulePaint();
              } else if (video.paused) {
                sink.failed("No playable video frame at this position.");
              }
              return;
            }
          }
        }
        if (width * height > 16 * 1024 * 1024) throw Error(failed);
        if (canvas.width !== width || canvas.height !== height) {
          canvas.width = width;
          canvas.height = height;
        }
        ctx.drawImage(video, 0, 0);
        seekTarget = undefined;
        presented++;
        if (mutedForSeek) video.muted = mutedForSeek = false;
        // Some browsers already report ended at the last drawable instant.
        // Keep a paused seek visible. Let a running movie present it before closing.
        if (!video.ended) endSeek = null;
        const finishing = endSeek === "playing";
        sink.frame(Math.round(time * US), video.paused && !finishing);
        if (finishing) nextPaint(() => sink.ended());
      } catch {
        sink.failed(failed);
        return;
      }
    }
  }
  const listen = (name, fn) => video.addEventListener(name, event => {
    if (event.isTrusted) fn();
  }, {signal:lifetime.signal});
  listen("playing", observe);
  listen("loadeddata", () => {
    loaded = true;
    if (!presented) schedulePaint();
  });
  listen("timeupdate", () => {
    // A held picture may span many cues and checkpoints without another frame callback.
    if (!awaitingSeek && !video.seeking && !video.paused && !video.ended) {
      sink.progress(Math.round(video.currentTime * US));
    }
  });
  listen("seeked", () => {
    if (video.seeking || !awaitingSeek) return;
    awaitingSeek = false;
    if (!video.ended || endSeek) schedulePaint();
    if (!video.paused && !video.ended) observe();
  });
  listen("pause", () => {
    if (video.paused && !video.ended) sink.paused(Math.round(video.currentTime * US));
  });
  listen("ended", () => {
    // The media task can arrive after a seek took us away from the end.
    if (!video.ended || video.seeking || endSeek) return;
    // The last instant can elapse before the replacement picture is drawn.
    if (presented === framesBeforeSeek) sink.failed("No playable video frame at this position.");
    else sink.ended();
  });
  listen("error", () => sink.failed(failed));
  return {
    async play(blob, offset) {
      // Calling play() on a native ended element would silently rewind it.
      if (!blob && endSeek && video.ended) return sink.ended();
      if (blob) {
        url = URL.createObjectURL(blob);
        restoring = offset > 0;
        // play() can start at zero before metadata lets us restore the clock.
        if (restoring && !video.muted) video.muted = mutedForSeek = true;
        listen("loadedmetadata", () => {
          if (!video.videoWidth || !video.videoHeight || !Number.isFinite(video.duration) || video.duration <= 0) {
            sink.failed(failed);
          } else if (restoring) {
            restoring = false;
            if (offset < video.duration) seekTo(offset);
            else if (!video.paused && !video.ended) paint();
          }
        });
        video.src = url;
      }
      // The first picture can reach the compositor before play() resolves,
      // including the picture at a restored position.
      const before = presented;
      observe();
      const request = playRequest = video.play();
      try {
        await request;
      } catch (error) {
        // A later pause can interrupt play() after a frame was delivered.
        if (playRequest === request) throw error;
        return;
      }
      if (playRequest !== request) return;
      // Resuming a held picture need not present a new decoded frame. Only
      // confirm playback if we can actually repaint this movie's pixels.
      if (!blob && before === presented && !video.paused && !video.ended) paint();
    },
    pause() {
      playRequest = null;
      unobserve();
      if (endSeek === "playing" && video.ended) {
        endSeek = "paused";
        sink.paused(Math.round(video.currentTime * US));
      } else video.pause();
    },
    seek(seconds) {
      if (seconds === video.duration) return sink.ended();
      endSeek = seconds > video.duration ? (video.paused ? "paused" : "playing") : null;
      seekTo(endSeek ? Math.max(0, video.duration - 1 / US) : seconds);
    },
    position:() => video.currentTime,
    stats:() => ({presented, decoded:video.getVideoPlaybackQuality?.().totalVideoFrames,
      decodedAudio:video.webkitAudioDecodedByteCount}),
    close() {
      lifetime.abort();
      unobserve();
      optionalOutput(() => video.pause());
      optionalOutput(() => video.removeAttribute("src"));
      optionalOutput(() => video.load());
      optionalOutput(() => video.remove());
      if (url) optionalOutput(() => URL.revokeObjectURL(url));
    },
  };
}

// One controller per workspace generation. DOM callbacks and decoder messages
// only queue observations. The serialized host loop owns persistence and the
// next application turn, including retries and synchronous navigation.
export function createBrowserPlayer({media, engine, owner, wake, open}) {
  const lifetime = new AbortController();
  const probe = document.createElement("video");
  const compatible = engine === "static" ? staticAvailable() : engine === "browser" &&
    typeof probe.requestVideoFrameCallback === "function" &&
    typeof probe.cancelVideoFrameCallback === "function" && typeof probe.play === "function" &&
    typeof URL.createObjectURL === "function" && typeof URL.revokeObjectURL === "function";
  const Decoder = engine === "static" ? staticDecoder : browserDecoder;
  const Captions = media?.captions;
  let session = null, pending = null, denied = false;
  const hiddenSubtitles = new Set();

  function subtitlesHidden(id) {
    return hiddenSubtitles.has(id);
  }
  let captionFontRequested = false;
  function showCaption(s, value = s.text.textContent) {
    s.text.hidden = !value || subtitlesHidden(s.id);
    if (!s.text.hidden && !s.plane.hidden && !captionFontRequested) {
      captionFontRequested = optionalOutput(() => Captions.prepare_visible_caption?.(value)) === true;
    }
  }
  function setSubtitlesHidden(id, hidden) {
    if (hidden) hiddenSubtitles.add(id);
    else hiddenSubtitles.delete(id);
    // A paused picture may have no further samples until playback resumes.
    if (session && session.id === id) showCaption(session);
  }
  function resetSubtitleVisibility() {
    hiddenSubtitles.clear();
    if (session) showCaption(session);
  }

  function supported() {
    return Boolean(compatible && media?.supported && !denied && !lifetime.signal.aborted);
  }
  function position(s) {
    const time = s.confirmed && !s.seeking && optionalOutput(() => s.decoder.position());
    return seconds(time) ? time : s.position;
  }
  function publish(s, status, save = false) {
    const now = performance.now();
    if (save) s.saved = now;
    s.published = now;
    pending = {id:s.id, status, position:s.position, save:save || Boolean(pending?.save && pending.id === s.id)};
    optionalOutput(() => media.report({engine, phase:s === session ? s.phase : "closed",
      position:s.position, ...s.decoder.stats()}));
    wake();
  }
  function timeout(s, ms, reason) {
    clearTimeout(s.timer);
    s.timer = setTimeout(() => { if (s === session) stop(reason); }, ms);
  }
  function stop(status = "Paused", ended = false) {
    const s = session;
    if (!s) return;
    session = null;
    s.position = ended ? 0 : position(s);
    clearTimeout(s.timer);
    try {
      if (!lifetime.signal.aborted) publish(s, status, true);
    } finally {
      optionalOutput(() => s.decoder.close());
      optionalOutput(() => s.captions?.free());
      s.plane.remove();
    }
  }
  function place() {
    const s = session;
    if (!s) return;
    const wasHidden = s.plane.hidden;
    s.plane.hidden = !placeVideo(s.plane, media.frame(), s.generation, owner);
    if (wasHidden && !s.plane.hidden) showCaption(s);
  }
  function displayCaption(s, pts) {
    const value = s.captions?.text_at(pts) ?? "";
    if (s.text.textContent !== value) {
      s.text.textContent = value;
      showCaption(s, value);
    }
  }
  function sinkFor(s) {
    function sample(pts, painted, paused) {
      if (session !== s || !Number.isSafeInteger(pts) || !seconds(pts / US)) return;
      const opening = s.phase === "opening";
      const seeking = s.seeking;
      // Advancing within a held picture updates timed text and the clock.
      // Only new canvas pixels can confirm an opening or seek.
      if (!painted && (!s.confirmed || seeking || s.phase !== "playing")) return;
      displayCaption(s, pts);
      if (s.phase === "pausing") return;
      if (!opening && !seeking && (s.phase !== "playing" || performance.now() - s.published < 1000)) return;
      if (opening || seeking) {
        clearTimeout(s.timer);
        s.confirmed = true;
        s.seeking = false;
        // A native pause can arrive between seeked and the replacement
        // picture. Publish its state with that picture, never the old clock.
        if (seeking && paused) s.phase = "paused";
        else if (opening) s.phase = "playing";
      }
      // Timed text can follow audio past the final seekable picture.
      s.position = painted ? pts / US : position(s);
      publish(s, s.phase === "playing" ? "Playing" : "Paused", seeking || performance.now() - s.saved >= 5000);
    }
    return {
      frame:(pts, paused) => sample(pts, true, paused),
      progress:pts => sample(pts, false),
      paused(pts) {
        if (session !== s || !s.confirmed || s.seeking) return;
        clearTimeout(s.timer);
        s.phase = "paused";
        s.position = seconds(pts / US) ? pts / US : s.position;
        displayCaption(s, Math.round(s.position * US));
        publish(s, "Paused", true);
      },
      failed(message) { if (session === s) stop(message); },
      ended() { if (session === s) stop("Video finished", true); },
    };
  }
  async function resume(s) {
    s.confirmed = false;
    s.phase = "opening";
    timeout(s, 45000, "Video took too long to open.");
    publish(s, "Opening video…");
    try {
      let blob;
      if (!s.opened) {
        const source = await open(s.item);
        if (session !== s) return;
        const type = formats[s.item.path.split(".").pop().toLowerCase()];
        if (!(source instanceof Blob) || !source.size || source.size > VIDEO_LIMIT || !type) {
          throw Error(failed);
        }
        blob = source.slice(0, source.size, type);
        s.opened = true;
      }
      await s.decoder.play(blob, s.position);
    } catch (error) {
      if (session === s) stop(error.name === "NotAllowedError"
        ? "Browser blocked playback. Select Play again in this tab." : failed);
    }
  }
  function start(item, offset, subtitles, gesture) {
    if (!supported()) throw Error(unsupported);
    if (!gesture?.() || document.hidden) throw Error("Select Play directly in this browser tab to allow playback.");
    if (session && session.id === item.id && session.phase === "paused" && !session.seeking) {
      void resume(session);
      return;
    }
    if (session) throw Error("A playback command is in progress.");
    const surface = makePlane(engine);
    const frame = media.frame();
    const generation = frame.snapshot.generation;
    if (!placeVideo(surface.plane, frame, generation, owner)) {
      throw Error("Scroll the video panel into view and select Play.");
    }
    const s = {...surface, generation, id:item.id, item, position:offset, saved:performance.now()};
    if (subtitles && Captions) {
      try { s.captions = new Captions(subtitles); }
      catch { throw Error("Clear the saved subtitles or choose a valid SRT or WebVTT file."); }
    }
    try {
      s.decoder = Decoder(s.canvas, sinkFor(s));
    } catch {
      s.captions?.free();
      throw Error("Unable to start the selected decoder. Check the Web package and browser.");
    }
    session = s;
    document.body.appendChild(s.plane);
    void resume(s);
  }

  const background = () => stop("Playback stopped when the page was hidden.");
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) background();
  }, {signal:lifetime.signal});
  document.addEventListener("freeze", background, {signal:lifetime.signal});
  window.addEventListener("pagehide", background, {signal:lifetime.signal});
  return {
    get supported() { return supported(); },
    get captions() { return Boolean(supported() && Captions); },
    get active() { return Boolean(session); },
    get pending() { return Boolean(pending); },
    get state() {
      return {playing:session?.phase === "playing", pausing:session?.phase === "pausing",
        seeking:Boolean(session?.seeking),
        opening:session?.phase === "opening", audio_missing:Boolean(session?.decoder.audioMissing)};
    },
    start, stop, place,
    subtitlesHidden, setSubtitlesHidden, resetSubtitleVisibility,
    pause() {
      if (!supported()) throw Error(unsupported);
      const s = session;
      if (s?.phase !== "playing") throw Error("No video is playing.");
      if (s.seeking) throw Error("Wait for the seek to finish.");
      s.phase = "pausing";
      timeout(s, 10000, "The decoder did not pause playback.");
      publish(s, "Pausing…");
      s.decoder.pause();
    },
    seek(seconds) {
      const s = session;
      if (!s) return false;
      if (s.seeking || !s.confirmed || !["playing", "paused"].includes(s.phase)) throw Error("Wait for playback.");
      // Only a synchronous refusal can use the live clock. Once dispatched,
      // keep the published checkpoint until a new picture confirms the seek.
      const before = position(s);
      s.seeking = true;
      const failure = "Could not seek to the requested position.";
      timeout(s, 10000, failure);
      try {
        s.decoder.seek(seconds);
      } catch {
        if (session === s && s.seeking) {
          s.position = before;
          stop(failure);
        }
      }
      return true;
    },
    checkedCaptions(input) {
      let text;
      try {
        text = typeof input === "string" ? input : new TextDecoder("utf-8", {fatal:true}).decode(input);
        new Captions(text).free();
      } catch {
        throw Error(invalidCaption);
      }
      return text;
    },
    setCaptions(text) {
      if (!supported() || !Captions) throw Error("UNSUPPORTED_CAPABILITY · Subtitles are unavailable.");
      if (session) {
        const next = text ? new Captions(text) : null;
        session.captions?.free();
        session.captions = next;
        displayCaption(session, Math.round(position(session) * US));
      }
    },
    checkpoint() {
      if (session?.confirmed) {
        session.position = position(session);
        publish(session, session.phase === "playing" ? "Playing" : "Paused", true);
      }
    },
    take() {
      const result = pending;
      pending = null;
      return result;
    },
    revoke() {
      denied = true;
      hiddenSubtitles.clear();
      stop("Playback access was revoked.");
      wake();
    },
    close() {
      lifetime.abort();
      hiddenSubtitles.clear();
      stop();
      pending = null;
    },
  };
}
