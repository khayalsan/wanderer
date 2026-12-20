import { useEffect, useRef, useState } from "react";
import { type MediaPreviewFormat } from "./mediaPreviewFormat";
import "./MediaQuickPreview.css";

const playbackUnavailable = "This format or codec can’t play here.";

export function MediaQuickPreview({ bytes, format }: { bytes: ArrayBuffer; format: MediaPreviewFormat }) {
  const media = useRef<HTMLMediaElement | null>(null);
  const [error, setError] = useState<string | null>(null);
  const { kind, mime } = format;

  useEffect(() => {
    const player = media.current;
    if (!player) return;
    if (!player.canPlayType(mime)) {
      setError(playbackUnavailable);
      return;
    }

    // A blob is scoped to this WebView and can be sought without opening
    // another native handle or exposing the filesystem through a URL.
    const source = URL.createObjectURL(new Blob([bytes], { type: mime }));
    let released = false;
    const release = () => {
      if (released) return;
      released = true;
      window.clearTimeout(timer);
      player.removeEventListener("error", onError);
      player.removeEventListener("loadedmetadata", onMetadata);
      player.pause();
      player.removeAttribute("src");
      player.load();
      URL.revokeObjectURL(source);
    };
    const onError = () => {
      const reason = player.error?.code === 3 || player.error?.code === 4
        ? playbackUnavailable : "This file couldn’t be played.";
      release();
      setError(reason);
    };
    const onMetadata = () => window.clearTimeout(timer);
    const timer = window.setTimeout(() => {
      release();
      setError("Playback didn’t load.");
    }, 10_000);
    player.addEventListener("error", onError);
    player.addEventListener("loadedmetadata", onMetadata);
    player.src = source;
    return release;
  }, [bytes, mime]);

  // Keep the media node mounted so its effect owns the same element and
  // resource through success, failure, replay, and teardown.
  const props = {
    ref: (element: HTMLMediaElement | null) => { media.current = element; },
    className: "quick-preview-media-player",
    "aria-label": kind === "audio" ? "Audio playback" : "Video playback",
    controls: true,
    controlsList: "nodownload noremoteplayback",
    disableRemotePlayback: true,
    preload: "metadata",
    tabIndex: 0,
    hidden: error !== null,
  } as const;

  return <div className="quick-preview-media">
    {kind === "audio" ? <audio {...props}/> : <video {...props} playsInline disablePictureInPicture/>}
    {error && <div className="quick-preview-state" role="status"><strong>Playback unavailable</strong><span>{error}</span></div>}
  </div>;
}
