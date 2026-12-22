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

## Developer-only X11 offer fixture

This is not a Wanderer clipboard feature. The normal binary has no entry
point to the fixture, and it does not change the earlier 1.x transport.
The opt-in example serves the two file formats from one fixed synthetic
ordinary file on a separately started, authenticated Xvfb. It uses the
already locked x11rb 0.13.2. The adapter refuses to connect to an arbitrary
desktop display: before sending the fixture cookie it checks that the
connected loopback peer belongs to the exact test Xvfb process. No packages
are installed by the test.

Build and run from the repository root, with existing Xvfb and Python GTK
3 introspection available:

```sh
cargo build --locked --manifest-path gpui/Cargo.toml \
  --example x11_copy_offer_fixture --features dev-x11-copy-offer
/usr/bin/python3 scripts/verify_gpui_x11_copy_offer.py \
  gpui/target/debug/examples/x11_copy_offer_fixture "$(command -v Xvfb)"
```

The independent GTK recipient requests the exact two MIME atoms, checks
their format and encoded bytes, and decodes the URI without opening it.
The Xlib recipient checks TARGETS, TIMESTAMP, bounded MULTIPLE, and refusal
of stale, unsupported, side-effect, and incremental transfers. Tests also
cover the same path replaced with byte-identical contents, lease expiry,
disposal, clipboard owner changes and newer timestamps, leaving PRIMARY
unchanged, and no read or content-capable open of the offered file.

The fixture owns CLIPBOARD only for its current lease. It checks the
source's held identity before supplying bytes, but a URI does not guarantee
the recipient will open that same object later. There is no clipboard
manager persistence, Windows or Wayland implementation, real file-manager
Paste, Cut, group offers, or production integration.
