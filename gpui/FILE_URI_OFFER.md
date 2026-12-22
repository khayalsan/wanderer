# Linux file reference offer codec (no transport)

The GPUI library can decode explicit byte payloads declared as
`text/uri-list` or `x-special/gnome-copied-files` into inert display rows.
It does not inspect the desktop clipboard, access paths, resolve symlinks,
classify files, read data, start a transfer, or carry any Cut or Paste
authority. The existing 1.x GTK implementation is unchanged.

The codec accepts a conservative Linux subset of
[RFC 8089](https://www.rfc-editor.org/rfc/rfc8089.html) local file URLs,
[RFC 3986](https://www.rfc-editor.org/rfc/rfc3986.html) path characters and
percent escapes, and [RFC 2483](https://www.rfc-editor.org/rfc/rfc2483.html)
URI-list records. It accepts only `file://` with no host or literal
`localhost`, exact absolute Unicode paths, and no query or fragment,
ambiguous segments, slash escapes, or system-managed roots. Path bytes
are decoded once without normalization; controls and directional text
controls are refused. URI lists allow comment lines. GNOME headers
`copy` and `cut` produce identical display values; neither is retained.
The limits are 1 MiB, 1,024 data records and 4,096 decoded bytes per path.

The copy-only encoder emits both formats from lexical absolute names.
The URI list has CRLF records; GNOME data has the literal `copy` header.
Encoding is not authorization to export a path. The future native adapter
must validate the checked local source and its selection lifetime before
export, and must bind incoming transport to the current selection and
recheck paths through separately held descriptors before authorizing
any file action. No native clipboard behavior was tested here.

```sh
cargo test --offline --locked --manifest-path gpui/Cargo.toml --lib file_uri_offer -- --test-threads=1
```
