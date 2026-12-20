# Audio and video in Quick Preview

On Windows and Linux, select a local media file and press Space. Use the
standard playback controls to play, pause, change volume or seek. Playback
does not start automatically. **Open in default app** stays available, including
when a missing codec, unsupported container or too-large file prevents playback.

This first pass supports matching file containers for MP3, WAV, FLAC, Ogg
(including Opus), M4A, MP4 and WebM. A supported extension is not a guarantee
that the WebView supports the specific codec. No new decoder or codec pack is
bundled, and the browser demo does not open local media.

## I/O and lifecycle

- The main-window command validates an ordinary local file, the extension and
  a matching container marker. Windows holds volume-bound ancestor and file
  handles, rejects reparse points and hard links, and disallows writing or
  deleting during the read. Linux binds a checked regular-file descriptor,
  rejects hard links and detected changes, and excludes special system trees.
- One finite snapshot of up to **32 MiB** plus a one-byte overflow probe is
  read, returned as binary IPC, and turned into a WebView-local object URL.
  No path is embedded in the URL, no asset/read protocol is opened, and the
  app does not fetch decoders. Seeking uses the native media element’s access
  to that finite Blob; it does not trigger another filesystem request.
- On failure, close, next file or reopen, detach and pause the element and
  revoke its old object URL. The existing Quick Preview cursor gates a stale
  native read. The file-size limit bounds IPC and in-memory copies, not just
  the native read; larger media must use the default app. True large-file
  streaming needs a separate handle-backed range path validated on both
  WebViews before it replaces this route.

## Native verification (Windows and Linux)

With disposable samples in the same test folder:

- Open a WAV or MP3 and a short MP4 or WebM. Confirm playback remains
  stopped until requested, seek near the end, pause, mute and replay. Check
  both Windows WebView2 and Linux WebKitGTK; actual codec support can differ.
- Tab through the browser media controls and **Open in default app**; verify
  arrow keys in the player do not switch files, while the header arrows
  still do. Escape should close the Quick Preview and restore focus.
- While playing, switch to a neighboring photo/PDF or close with Escape.
  Audio must stop. Open a second media file immediately and confirm only its
  own playback is available. Repeat while a different preview read is pending.
- Check a supported extension with an unavailable codec, a mislabeled file,
  a file above 32 MiB, and a removed or linked path. Verify the appropriate
  failure, no outside-root/link bypass and no playback without a checked
  snapshot. Use **Open in default app** to verify the existing explicit handoff.
- With the network offline, open supported fixtures. Verify no online
  dependency is necessary on a machine with its codecs already installed.
