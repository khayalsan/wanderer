#!/usr/bin/env python3
"""Owned private Xvfb + independent GTK/Xlib recipients; no host clipboard use."""

import ctypes as C
import ctypes.util
import os
import secrets
import select
import socket
import struct
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path
from urllib.parse import quote

LEAF = "Synthetic Ω # 100%.txt"
URI = "text/uri-list"
GNOME = "x-special/gnome-copied-files"
TARGETS = {"TARGETS", "TIMESTAMP", "MULTIPLE", URI, GNOME}
UNSUPPORTED = ("UTF8_STRING", "STRING", "TEXT", "text/plain", "INCR", "DELETE",
               "application/x-wanderer-unoffered-fixture")


def check(value, what):
    if not value:
        raise AssertionError(what)


def ready(file, seconds=6):
    check(select.select([file], [], [], seconds)[0], "timed out reading fixture")
    data = file.readline().strip()
    check(data, "fixture exited without expected response")
    return data


def clean(process):
    if process.poll() is None:
        process.terminate()
    try:
        process.wait(timeout=3)
    except sp.TimeoutExpired:
        process.kill()
        process.wait(timeout=3)
    for channel in (process.stdin, process.stdout, process.stderr):
        if channel is not None:
            channel.close()


class SelectionEvent(C.Structure):
    _fields_ = [
        ("type", C.c_int), ("serial", C.c_ulong), ("send_event", C.c_int),
        ("display", C.c_void_p), ("requestor", C.c_ulong),
        ("selection", C.c_ulong), ("target", C.c_ulong),
        ("property", C.c_ulong), ("time", C.c_ulong),
    ]


class XEvent(C.Union):
    _fields_ = [("type", C.c_int), ("selection", SelectionEvent), ("pad", C.c_long * 24)]


class Xlib:
    def __init__(self, display, auth):
        aid = C.c_ulong
        ptr = C.c_void_p
        ip = C.c_int
        char = C.c_char_p
        lib = C.CDLL(ctypes.util.find_library("X11"), use_errno=True)

        def f(name, result, *args):
            call = getattr(lib, name)
            call.argtypes = args
            call.restype = result
            return call

        cookie = Path(auth).read_bytes()[-16:]
        auth_name = b"MIT-MAGIC-COOKIE-1"
        f("XSetAuthorization", None, char, ip, char, ip)(auth_name, len(auth_name), cookie, len(cookie))
        self.dpy = f("XOpenDisplay", ptr, char)(display.encode())
        check(self.dpy, "the raw requester could not open the private display")
        self.close = f("XCloseDisplay", ip, ptr)
        self.conn = f("XConnectionNumber", ip, ptr)(self.dpy)
        root = f("XDefaultRootWindow", aid, ptr)(self.dpy)
        window = f("XCreateSimpleWindow", aid, ptr, aid, ip, ip, C.c_uint,
                   C.c_uint, C.c_uint, aid, aid)
        self.win = window(self.dpy, root, 0, 0, 1, 1, 0, 0, 0)
        self.intern = f("XInternAtom", aid, ptr, char, ip)
        self.select_owner = f("XSetSelectionOwner", ip, ptr, aid, aid, aid)
        self.get_owner = f("XGetSelectionOwner", aid, ptr, aid)
        self.sync = f("XSync", ip, ptr, ip)
        self.request = f("XConvertSelection", ip, ptr, aid, aid, aid, aid, aid)
        self.pending = f("XPending", ip, ptr)
        self.next = f("XNextEvent", ip, ptr, C.POINTER(XEvent))
        self.setprop = f("XChangeProperty", ip, ptr, aid, aid, aid, ip, ip, ptr, ip)
        self.vmfree = f("XFree", ip, ptr)
        self.getprop = f("XGetWindowProperty", ip, ptr, aid, aid, C.c_long, C.c_long,
                         ip, aid, C.POINTER(aid), C.POINTER(ip), C.POINTER(aid),
                         C.POINTER(aid), C.POINTER(ptr))

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close(self.dpy)

    def atom(self, name):
        return self.intern(self.dpy, name.encode(), 0)

    def owner(self, selection="CLIPBOARD"):
        return self.get_owner(self.dpy, self.atom(selection))

    def own(self, selection="CLIPBOARD"):
        self.select_owner(self.dpy, self.atom(selection), self.win, 0)
        self.sync(self.dpy, 0)
        check(self.owner(selection) == self.win, "external owner did not acquire selection")

    def property(self, property_id):
        kind, fmt, count, remaining, data = C.c_ulong(), C.c_int(), C.c_ulong(), C.c_ulong(), C.c_void_p()
        status = self.getprop(self.dpy, self.win, property_id, 0, 4096, 1, 0,
                              C.byref(kind), C.byref(fmt), C.byref(count),
                              C.byref(remaining), C.byref(data))
        try:
            check(status == 0 and remaining.value == 0, "unexpected X property length")
            if kind.value == 0:
                return None
            if fmt.value == 32:
                item = tuple((C.c_ulong * count.value).from_address(data.value))
            else:
                check(fmt.value == 8, "unexpected X property format")
                item = C.string_at(data.value, count.value)
            return kind.value, fmt.value, item
        finally:
            if data.value:
                self.vmfree(data)

    def ask(self, target, *, when=0, pairs=None):
        selection, target_id = self.atom("CLIPBOARD"), self.atom(target)
        property_id = self.atom("_WANDERER_INDEPENDENT_REQUEST")
        if pairs is not None:
            flat = (C.c_ulong * len(pairs))(*pairs)
            self.setprop(self.dpy, self.win, property_id, self.atom("ATOM_PAIR"),
                         32, 0, C.cast(flat, C.c_void_p), len(flat))
        self.request(self.dpy, selection, target_id, property_id, self.win, when)
        self.sync(self.dpy, 0)
        end = time.monotonic() + 3
        while time.monotonic() < end:
            if self.pending(self.dpy):
                event = XEvent()
                self.next(self.dpy, C.byref(event))
                if event.type != 31:
                    continue
                e = event.selection
                check(e.requestor == self.win and e.selection == selection and
                      e.target == target_id, "unrelated SelectionNotify")
                if e.property == 0:
                    return None
                check(e.property == property_id, "unexpected reply property")
                return self.property(e.property)
            select.select([self.conn], [], [], 0.04)
        raise AssertionError(f"timed out requesting {target}")


def gtk_request(path):
    import gi
    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import Gdk, Gtk
    initialized, _ = Gtk.init_check([])
    check(initialized, "GTK could not connect to the private Xvfb")
    check(type(Gdk.Display.get_default()).__name__.startswith("X11"), "GTK used another backend")
    clip = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
    good, targets = clip.wait_for_targets()
    check(good and {value.name() for value in targets} == TARGETS, "GTK observed wrong targets")
    as_uri = ("file://" + quote(path, safe="/")).encode("ascii")
    for mime, expected in ((URI, as_uri + b"\r\n"), (GNOME, b"copy\n" + as_uri)):
        exact = clip.wait_for_contents(Gdk.Atom.intern(mime, False))
        check(exact.get_data_type().name() == mime and exact.get_format() == 8,
              f"GTK received wrong type/format for {mime}")
        check(bytes(exact.get_data()) == expected, f"GTK received wrong bytes for {mime}")
    check(clip.wait_for_uris() == [as_uri.decode()], "GTK could not semantically receive file URI")
    check(clip.wait_for_text() is None, "text fallback unexpectedly exists")
    print("independent GTK: exact typed URI and GNOME copy + one decoded URI; no text")


def send(process, command):
    process.stdin.write(command + "\n")
    process.stdin.flush()


def start_owner(binary, scope, display, server, env):
    owner = sp.Popen([binary, scope, display, str(server.pid)], env=env, text=True,
                     stdin=sp.PIPE, stdout=sp.PIPE)
    try:
        tag, window, stamp, baseline = ready(owner.stdout).split()
        check(tag == "READY" and int(stamp) > 0, "unbound owner fixture")
        return owner, int(window), int(stamp), int(baseline)
    except BaseException:
        clean(owner)
        raise


def acquire(owner, peer, window, stamp):
    send(owner, "GO")
    check(ready(owner.stdout) == f"OWNED {window} {stamp}", "fixture claim was not verified")
    check(peer.owner() == window, "independent Xlib could not see claimed window")


def check_reads(peer, stamp):
    atoms = {name: peer.atom(name) for name in TARGETS}
    kind, fmt, targets = peer.ask("TARGETS")
    check((kind, fmt, set(targets)) == (peer.atom("ATOM"), 32, set(atoms.values())), "raw MIME targets")
    check(peer.ask("TIMESTAMP") == (peer.atom("INTEGER"), 32, (stamp,)), "wrong TIMESTAMP")
    for target in UNSUPPORTED:
        check(peer.ask(target) is None, f"unsupported target was served: {target}")
    check(peer.ask(URI, when=(stamp - 1) & 0xffffffff) is None, "stale time was served")
    out_uri = peer.atom("_WANDERER_INDEPENDENT_URI_RESULTS")
    out_other = peer.atom("_WANDERER_INDEPENDENT_OTHER_RESULTS")
    steal = peer.atom("DELETE")
    answer = peer.ask("MULTIPLE", pairs=[atoms[URI], out_uri, steal, out_other])
    check(answer == (peer.atom("ATOM_PAIR"), 32, (atoms[URI], out_uri, 0, out_other)),
          "wrong bounded MULTIPLE success/refusal")
    result = peer.property(out_uri)
    check(result[:2] == (atoms[URI], 8) and result[2].endswith(b"\r\n"), "wrong MULTIPLE URI property")
    check(peer.property(out_other) is None, "side-effect output appeared")
    check(peer.ask("MULTIPLE", pairs=[atoms[URI], out_uri] * 9) is None, "oversize MULTIPLE accepted")
    check(peer.ask("MULTIPLE", pairs=[atoms[URI]]) is None, "malformed MULTIPLE accepted")
    check(peer.ask("MULTIPLE", pairs=[atoms["MULTIPLE"], out_uri]) ==
          (peer.atom("ATOM_PAIR"), 32, (0, out_uri)), "recursive MULTIPLE accepted")
    print("independent Xlib: exact TARGETS/TIMESTAMP; bounded MULTIPLE; unsupported/stale transfers refused")


class Watch:
    """Observe real content-capable opens/access; O_PATH does not trigger either."""
    def __init__(self, scope):
        library = C.CDLL(None, use_errno=True)
        self.fd = library.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
        if self.fd < 0:
            raise OSError(C.get_errno(), "inotify_init1")
        # IN_OPEN | IN_ACCESS on the one fixed source name and its swap.
        if library.inotify_add_watch(self.fd, os.fsencode(scope), 0x21) < 0:
            os.close(self.fd)
            raise OSError(C.get_errno(), "inotify_add_watch")

    def __enter__(self):
        return self

    def __exit__(self, *_):
        os.close(self.fd)

    def source_events(self):
        names = []
        while True:
            try:
                data = os.read(self.fd, 65536)
            except BlockingIOError:
                return names
            offset = 0
            while offset < len(data):
                _, mask, _, length = struct.unpack_from("iIII", data, offset)
                check(mask & 0x4000 == 0, "inotify overflowed")
                name = data[offset + 16:offset + 16 + length].split(b"\0", 1)[0]
                if mask & 0x21 and name == os.fsencode(LEAF):
                    names.append(mask)
                offset += 16 + length


def run_cases(binary, scope, display, server, env):
    source = Path(scope, LEAF)
    source.write_text("Synthetic Copy-offer fixture. This file should not be opened.\n")
    with (Watch(scope) as watch,
          Xlib(env["DISPLAY"], env["XAUTHORITY"]) as receiver,
          Xlib(env["DISPLAY"], env["XAUTHORITY"]) as other):
        other.own("PRIMARY")
        other.own()
        owner, window, stamp, baseline = start_owner(binary, scope, display, server, env)
        try:
            check(baseline == other.win, "incorrect prior CLIPBOARD owner")
            acquire(owner, receiver, window, stamp)
            check(receiver.owner("PRIMARY") == other.win, "PRIMARY changed")
            command = [sys.executable, __file__, "--gtk-reader", str(source)]
            sp.run(command, env=env, timeout=8, check=True)
            check_reads(receiver, stamp)
            send(owner, "STOP")
            check(ready(owner.stdout) == "DISPOSED", "fixture did not dispose")
            check(owner.wait(timeout=3) == 0 and receiver.owner() == 0, "disposed offer persisted")
            check(receiver.owner("PRIMARY") == other.win, "PRIMARY changed on disposal")
        finally:
            clean(owner)

        # Same contents, same approved URI, different inode: do not serve.
        owner, window, stamp, _ = start_owner(binary, scope, display, server, env)
        try:
            acquire(owner, receiver, window, stamp)
            replacement = source.with_suffix(".replacement")
            replacement.write_text("Synthetic Copy-offer fixture. This file should not be opened.\n")
            replacement.replace(source)
            check(receiver.ask(URI) is None and receiver.ask(GNOME) is None,
                  "replaced fixture leaf was served")
            send(owner, "STOP")
            check(ready(owner.stdout) == "DISPOSED", "stale source owner did not dispose")
        finally:
            clean(owner)

        owner, window, stamp, _ = start_owner(binary, scope, display, server, env)
        try:
            acquire(owner, receiver, window, stamp)
            other.own()
            check(ready(owner.stdout) == "PREEMPTED", "SelectionClear did not retire the owner")
            check(owner.wait(timeout=3) == 0 and receiver.owner() == other.win,
                  "owner loss cleared or reclaimed the newer selection")
        finally:
            clean(owner)

        # Ownership changed after lease, before the worker is allowed to claim.
        owner, _, _, _ = start_owner(binary, scope, display, server, env)
        try:
            receiver.own()
            send(owner, "GO")
            check(ready(owner.stdout) == "REFUSED", "stale lease claimed a newer clipboard")
            check(owner.wait(timeout=3) == 0 and other.owner() == receiver.win,
                  "new owner was overwritten or cleared")
        finally:
            clean(owner)

        # Even with the same previous owner window, a newer X11 timestamp fences
        # the delayed claim. No relying only on GetSelectionOwner's window equality.
        owner, _, _, baseline = start_owner(binary, scope, display, server, env)
        try:
            check(baseline == receiver.win, "same-owner test did not capture expected owner")
            time.sleep(0.02)
            receiver.own()
            send(owner, "GO")
            check(ready(owner.stdout) == "REFUSED", "same-window newer timestamp was ignored")
            check(owner.wait(timeout=3) == 0 and other.owner() == receiver.win,
                  "same-window re-copy was overwritten or cleared")
        finally:
            clean(owner)

        owner, _, _, baseline = start_owner(binary, scope, display, server, env)
        try:
            check(baseline == receiver.win, "expiry test did not capture current owner")
            # No GO: the bounded authorization must expire without a claim.
            check(ready(owner.stdout) == "REFUSED", "an unapproved lease did not expire")
            check(owner.wait(timeout=3) == 0 and other.owner() == receiver.win,
                  "expired lease changed or cleared the existing owner")
        finally:
            clean(owner)

        check(watch.source_events() == [], "the offered file was opened for content/access")
        # Verify the watcher independently; opening for this positive control
        # does not read file data and happens after all clipboard tests.
        with source.open("rb"):
            pass
        check(any(mask & 0x20 for mask in watch.source_events()), "file-open watcher was not live")
    print("private Xvfb: same-byte replacement, disposal, newer epoch, selection loss, expiry, unchanged PRIMARY and no content opens")


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--gtk-reader":
        path = Path(sys.argv[2]).resolve(strict=True)
        auth = Path(os.environ["XAUTHORITY"]).resolve(strict=True)
        check(auth.parent == path.parent and auth.name == "xauth" and path.name == LEAF
              and path.parent.name.startswith("wanderer-x11-copy-test-")
              and os.environ.get("DISPLAY", "").startswith("127.0.0.1:"),
              "GTK reader requires the private fixture display and file")
        gtk_request(str(path))
        return
    check(len(sys.argv) == 3, "usage: verify_gpui_x11_copy_offer.py EXAMPLE_BINARY XVFB")
    binary, xvfb = [str(Path(name).resolve(strict=True)) for name in sys.argv[1:]]
    check(Path(xvfb).name == "Xvfb", "specify a real Xvfb binary")
    with tempfile.TemporaryDirectory(prefix="wanderer-x11-copy-test-") as scope:
        os.chmod(scope, 0o700)
        auth = Path(scope, "xauth")
        name = b"MIT-MAGIC-COOKIE-1"
        cookie = secrets.token_bytes(16)
        auth.write_bytes(struct.pack(">HHHH", 0xffff, 0, 0, len(name)) +
                         name + struct.pack(">H", len(cookie)) + cookie)
        auth.chmod(0o600)
        for _ in range(20):
            number = 1800 + secrets.randbelow(1600)
            try:
                with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
                    probe.bind(("127.0.0.1", 6000 + number))
                if not Path(f"/tmp/.X{number}-lock").exists():
                    break
            except OSError:
                pass
        else:
            raise AssertionError("could not reserve a private Xvfb test display")
        display = str(number)
        server = sp.Popen([xvfb, f":{display}", "-nolisten", "local", "-nolisten", "unix",
                           "-listen", "tcp", "-auth", str(auth), "-noreset",
                           "-screen", "0", "640x480x24"], stdin=sp.DEVNULL)
        try:
            deadline = time.monotonic() + 6
            while True:
                check(server.poll() is None, "private Xvfb startup failed")
                try:
                    with socket.create_connection(("127.0.0.1", 6000 + number), timeout=0.2):
                        pass
                    break
                except OSError:
                    check(time.monotonic() < deadline, "private Xvfb startup timed out")
                    time.sleep(0.04)
            env = dict(os.environ, DISPLAY=f"127.0.0.1:{display}",
                       XAUTHORITY=str(auth), GDK_BACKEND="x11")
            env.pop("WAYLAND_DISPLAY", None)
            run_cases(binary, scope, display, server, env)
        finally:
            clean(server)


if __name__ == "__main__":
    main()
