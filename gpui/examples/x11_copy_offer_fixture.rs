//! Developer-only bounded selection owner. The default app cannot launch this.
//! Only the private local Xvfb fixture and its fixed synthetic leaf are accepted.

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The native Copy offer fixture requires Linux/Xvfb.");
    std::process::exit(1);
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    linux::run()
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        collections::HashSet,
        error::Error,
        fs::{self, File, Metadata, OpenOptions},
        io::{self, BufRead, Write},
        net::{Ipv4Addr, SocketAddrV4, TcpStream},
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::fs::{MetadataExt, OpenOptionsExt},
        },
        path::{Path, PathBuf},
        sync::mpsc::{self, TryRecvError},
        thread,
        time::{Duration, Instant},
    };
    use wanderer_gpui::file_uri_offer::{CopyPayloads, encode_copy};
    use x11rb::{
        COPY_DEPTH_FROM_PARENT, NONE,
        connection::{Connection, RequestConnection},
        protocol::{Event, xproto::*},
        rust_connection::{DefaultStream, RustConnection},
        wrapper::ConnectionExt as _,
    };

    const LEAF: &str = "Synthetic Ω # 100%.txt";
    const MAX_WIRE: usize = 12_320;
    const MAX_PAIRS: u32 = 8;
    const RUN_LIMIT: Duration = Duration::from_secs(20);
    const LEASE_LIMIT: Duration = Duration::from_secs(4);
    const AUTH_NAME: &[u8] = b"MIT-MAGIC-COOKIE-1";
    type Result<T> = std::result::Result<T, Box<dyn Error>>;

    x11rb::atom_manager! {
        Atoms: AtomCookies {
            CLIPBOARD,
            TARGETS,
            TIMESTAMP,
            MULTIPLE,
            ATOM_PAIR,
            URI_LIST: b"text/uri-list",
            GNOME: b"x-special/gnome-copied-files",
            CLOCK: b"_WANDERER_COPY_FIXTURE_SERVER_TIME",
        }
    }

    // Check the connected loopback socket is accepted by the test runner's
    // actual Xvfb process, not just that DISPLAY/port text looks plausible.
    // No cookie or X11 requests are sent before the peer is verified.
    fn verified_peer(stream: &TcpStream, pid: i32) -> Result<()> {
        fn node(address: std::net::SocketAddr) -> Result<String> {
            let std::net::SocketAddr::V4(address) = address else {
                return Err("Expected loopback IPv4".into());
            };
            if !address.ip().is_loopback() {
                return Err("Expected loopback IPv4".into());
            }
            Ok(format!(
                "{:08X}:{:04X}",
                u32::from_le_bytes(address.ip().octets()),
                address.port()
            ))
        }
        let local = node(stream.peer_addr()?)?;
        let remote = node(stream.local_addr()?)?;
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            let table = fs::read_to_string(format!("/proc/{pid}/net/tcp"))?;
            let inode = table.lines().skip(1).find_map(|line| {
                let columns: Vec<_> = line.split_whitespace().collect();
                (columns.get(1) == Some(&local.as_str())
                    && columns.get(2) == Some(&remote.as_str())
                    && columns.get(3) == Some(&"01"))
                .then(|| columns.get(9).copied())
                .flatten()
            });
            if let Some(inode) = inode.filter(|inode| *inode != "0") {
                let socket = format!("socket:[{inode}]");
                if fs::read_dir(format!("/proc/{pid}/fd"))?
                    .filter_map(|entry| entry.ok())
                    .any(|entry| {
                        fs::read_link(entry.path())
                            .is_ok_and(|link| link.as_os_str() == socket.as_str())
                    })
                {
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(8));
        }
        Err("The loopback peer is not the test runner's Xvfb process".into())
    }

    fn fixture_connection(scope: &Path, display: u16, pid: i32) -> Result<RustConnection> {
        if fs::metadata(format!("/proc/{pid}"))?.uid() != unsafe { libc::geteuid() }
            || fs::read_link(format!("/proc/{pid}/exe"))?.file_name() != Some("Xvfb".as_ref())
        {
            return Err("The test server is not an owned Xvfb process".into());
        }
        let command = fs::read(format!("/proc/{pid}/cmdline"))?;
        let arguments: Vec<_> = command.split(|byte| *byte == 0).collect();
        let auth = scope.join("xauth");
        let display_arg = format!(":{display}");
        if !arguments
            .windows(2)
            .any(|pair| pair == [b"-auth", auth.as_os_str().as_encoded_bytes()])
            || !arguments
                .windows(2)
                .any(|pair| pair == [b"-listen".as_slice(), b"tcp".as_slice()])
            || !arguments.contains(&display_arg.as_bytes())
        {
            return Err("Xvfb was not launched with the private fixture settings".into());
        }
        let port = 6000u16.checked_add(display).ok_or("Invalid fixture port")?;
        let stream = TcpStream::connect_timeout(
            &SocketAddrV4::new(Ipv4Addr::LOCALHOST, port).into(),
            Duration::from_secs(1),
        )?;
        verified_peer(&stream, pid)?;
        let credential = fs::read(auth)?;
        let cookie = credential
            .strip_prefix(b"\xff\xff\x00\x00\x00\x00\x00\x12MIT-MAGIC-COOKIE-1\x00\x10")
            .filter(|value| value.len() == 16)
            .ok_or("Unexpected fixture authorization record")?;
        let (stream, _) = DefaultStream::from_tcp_stream(stream)?;
        Ok(RustConnection::connect_to_stream_with_auth_info(
            stream,
            0,
            AUTH_NAME.to_vec(),
            cookie.to_vec(),
        )?)
    }

    #[derive(PartialEq, Eq)]
    struct Revision {
        dev: u64,
        ino: u64,
        changed: (i64, i64),
        modified: (i64, i64),
        size: u64,
    }

    fn revision(m: &Metadata) -> Result<Revision> {
        if !m.is_file() || m.nlink() != 1 {
            return Err("The fixture leaf is not an ordinary single-link file".into());
        }
        Ok(Revision {
            dev: m.dev(),
            ino: m.ino(),
            changed: (m.ctime(), m.ctime_nsec()),
            modified: (m.mtime(), m.mtime_nsec()),
            size: m.len(),
        })
    }

    fn open_leaf(directory: &File) -> io::Result<File> {
        let leaf = std::ffi::CString::new(LEAF)?;
        // SAFETY: fixed single name and an open directory; only metadata can
        // be obtained from this O_PATH FD. Symlinks fail the type check.
        let fd = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                leaf.as_ptr(),
                libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    struct Offer {
        scope: PathBuf,
        directory: File,
        held: File,
        source: Revision,
        bytes: CopyPayloads,
    }

    impl Offer {
        fn bind(scope: PathBuf) -> Result<Self> {
            let directory = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_PATH | libc::O_NOFOLLOW | libc::O_DIRECTORY)
                .open(&scope)?;
            let held = open_leaf(&directory)?;
            let source = revision(&held.metadata()?)?;
            let file = scope.join(LEAF);
            let bytes = encode_copy(&[file.to_str().ok_or("Non-UTF-8 fixture path")?])
                .map_err(|_| "Fixture filename cannot be encoded")?;
            let offer = Self {
                scope,
                directory,
                held,
                source,
                bytes,
            };
            if !offer.current() {
                return Err("Fixture source changed while binding".into());
            }
            Ok(offer)
        }

        fn current(&self) -> bool {
            let directory_path = format!("/proc/self/fd/{}", self.directory.as_raw_fd());
            fs::read_link(directory_path).is_ok_and(|name| name == self.scope)
                && self
                    .held
                    .metadata()
                    .ok()
                    .and_then(|m| revision(&m).ok())
                    .as_ref()
                    == Some(&self.source)
                && open_leaf(&self.directory)
                    .ok()
                    .and_then(|file| file.metadata().ok())
                    .and_then(|m| revision(&m).ok())
                    .as_ref()
                    == Some(&self.source)
        }
    }

    struct Selection<'a> {
        conn: &'a RustConnection,
        atoms: Atoms,
        window: Window,
        timestamp: Timestamp,
        baseline: Window,
    }

    fn stamp(conn: &RustConnection, window: Window, atom: Atom) -> Result<Timestamp> {
        conn.change_property8(PropMode::REPLACE, window, atom, AtomEnum::INTEGER, &[0])?
            .check()?;
        let deadline = Instant::now() + LEASE_LIMIT;
        while Instant::now() < deadline {
            if let Some(Event::PropertyNotify(event)) = conn.poll_for_event()?
                && event.window == window
                && event.atom == atom
                && event.time != 0
            {
                return Ok(event.time);
            }
            thread::sleep(Duration::from_millis(2));
        }
        Err("No current server timestamp".into())
    }

    impl Selection<'_> {
        fn owner(&self) -> Result<Window> {
            Ok(self
                .conn
                .get_selection_owner(self.atoms.CLIPBOARD)?
                .reply()?
                .owner)
        }

        fn current(&self) -> bool {
            self.owner().is_ok_and(|owner| owner == self.window)
        }

        fn claim(&self, offer: &Offer, deadline: Instant) -> Result<bool> {
            if !offer.current() || Instant::now() >= deadline || self.owner()? != self.baseline {
                return Ok(false);
            }
            self.conn
                .set_selection_owner(self.window, self.atoms.CLIPBOARD, self.timestamp)?
                .check()?;
            Ok(self.current())
        }

        fn supported(&self) -> [Atom; 5] {
            [
                self.atoms.TARGETS,
                self.atoms.TIMESTAMP,
                self.atoms.MULTIPLE,
                self.atoms.URI_LIST,
                self.atoms.GNOME,
            ]
        }

        fn convert(
            &self,
            window: Window,
            property: Atom,
            target: Atom,
            offer: &Offer,
        ) -> Result<bool> {
            if property == NONE || !self.current() || !offer.current() {
                return Ok(false);
            }
            let atoms = &self.atoms;
            if target == atoms.TARGETS {
                Ok(self
                    .conn
                    .change_property32(
                        PropMode::REPLACE,
                        window,
                        property,
                        AtomEnum::ATOM,
                        &self.supported(),
                    )?
                    .check()
                    .is_ok())
            } else if target == atoms.TIMESTAMP {
                Ok(self
                    .conn
                    .change_property32(
                        PropMode::REPLACE,
                        window,
                        property,
                        AtomEnum::INTEGER,
                        &[self.timestamp],
                    )?
                    .check()
                    .is_ok())
            } else {
                let bytes = if target == atoms.URI_LIST {
                    &offer.bytes.uri_list
                } else if target == atoms.GNOME {
                    &offer.bytes.gnome_copied_files
                } else {
                    return Ok(false);
                };
                if bytes.len() > MAX_WIRE || bytes.len() + 28 > self.conn.maximum_request_bytes() {
                    return Ok(false); // no text, truncation or INCR fallback
                }
                Ok(self
                    .conn
                    .change_property8(PropMode::REPLACE, window, property, target, bytes)?
                    .check()
                    .is_ok())
            }
        }

        fn multiple(&self, window: Window, property: Atom, offer: &Offer) -> Result<bool> {
            let atoms = &self.atoms;
            if property == NONE {
                return Ok(false);
            }
            let Ok(reply) = self
                .conn
                .get_property(false, window, property, atoms.ATOM_PAIR, 0, 2 * MAX_PAIRS)?
                .reply()
            else {
                return Ok(false);
            };
            if reply.type_ != atoms.ATOM_PAIR
                || reply.format != 32
                || reply.bytes_after != 0
                || reply.value_len == 0
                || reply.value_len % 2 != 0
            {
                return Ok(false);
            }
            let Some(values) = reply.value32() else {
                return Ok(false);
            };
            let mut fields: Vec<_> = values.collect();
            let mut properties = HashSet::new();
            for pair in fields.chunks_exact_mut(2) {
                let [target, destination] = *pair else {
                    unreachable!()
                };
                if destination == NONE
                    || destination == property
                    || target == atoms.MULTIPLE
                    || !properties.insert(destination)
                    || !self.convert(window, destination, target, offer)?
                {
                    pair[0] = NONE;
                }
            }
            Ok(self
                .conn
                .change_property32(
                    PropMode::REPLACE,
                    window,
                    property,
                    atoms.ATOM_PAIR,
                    &fields,
                )?
                .check()
                .is_ok())
        }

        fn supply(&self, event: SelectionRequestEvent, offer: &Offer) -> Result<()> {
            // Real requests, this offer and a normal half-range event time;
            // no stale request may obtain a newer generation's data.
            if event.response_type != SELECTION_REQUEST_EVENT
                || event.owner != self.window
                || event.selection != self.atoms.CLIPBOARD
                || event.requestor == self.window
            {
                return Ok(());
            }
            // CurrentTime asks the Server's present owner; a real request
            // addressed to our exact still-owned window is safe to honor.
            let old = event.time != 0 && event.time.wrapping_sub(self.timestamp) >= 1 << 31;
            let property = if event.property == NONE && event.target != self.atoms.MULTIPLE {
                event.target
            } else {
                event.property
            };
            let successful = !old
                && self.current()
                && offer.current()
                && if event.target == self.atoms.MULTIPLE {
                    self.multiple(event.requestor, property, offer)?
                } else {
                    self.convert(event.requestor, property, event.target, offer)?
                };
            // Refusal is an ordinary SelectionNotify with property NONE; don't
            // leave unrelated reader property data or claim another selection.
            let reply = SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: event.time,
                requestor: event.requestor,
                selection: event.selection,
                target: event.target,
                property: if successful { property } else { NONE },
            };
            let _ = self
                .conn
                .send_event(false, event.requestor, EventMask::NO_EVENT, reply)?
                .check();
            Ok(())
        }
    }

    fn print(value: &str) -> Result<()> {
        println!("{value}");
        io::stdout().flush()?;
        Ok(())
    }

    pub fn run() -> Result<()> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let [scope, display, pid] = args.as_slice() else {
            return Err("Use the isolated Python fixture runner".into());
        };
        let scope = fs::canonicalize(scope)?;
        let info = scope.metadata()?;
        if !scope
            .file_name()
            .and_then(|v| v.to_str())
            .is_some_and(|v| v.starts_with("wanderer-x11-copy-test-"))
            || info.uid() != unsafe { libc::geteuid() }
            || info.mode() & 0o777 != 0o700
        {
            return Err("The private synthetic fixture directory is required".into());
        }
        let display: u16 = display.to_str().ok_or("Invalid fixture display")?.parse()?;
        let pid: i32 = pid.to_str().ok_or("Invalid fixture server PID")?.parse()?;
        let conn = fixture_connection(&scope, display, pid)?;
        let window = conn.generate_id()?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            conn.setup().roots[0].root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?
        .check()?;
        let atoms = Atoms::new(&conn)?.reply()?;
        let baseline = conn.get_selection_owner(atoms.CLIPBOARD)?.reply()?.owner;
        let timestamp = stamp(&conn, window, atoms.CLOCK)?;
        let deadline = Instant::now() + LEASE_LIMIT;
        let selection = Selection {
            conn: &conn,
            atoms,
            window,
            timestamp,
            baseline,
        };
        let offer = Offer::bind(scope)?;
        let (send, receive) = mpsc::sync_channel(2);
        thread::spawn(move || {
            for line in io::stdin().lock().lines().take(2) {
                let Ok(line) = line else { break };
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        print(&format!("READY {window} {timestamp} {baseline}"))?;
        if receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .as_deref()
            != Ok("GO")
            || !selection.claim(&offer, deadline)?
        {
            print("REFUSED")?;
            return Ok(());
        }
        print(&format!("OWNED {window} {timestamp}"))?;
        let deadline = Instant::now() + RUN_LIMIT;
        let reason = 'serve: loop {
            if Instant::now() >= deadline {
                break "EXPIRED";
            }
            match receive.try_recv() {
                Ok(_) | Err(TryRecvError::Disconnected) => break "DISPOSED",
                Err(TryRecvError::Empty) => {}
            }
            for _ in 0..16 {
                match conn.poll_for_event()? {
                    Some(Event::SelectionClear(event))
                        if event.response_type == SELECTION_CLEAR_EVENT
                            && event.owner == window
                            && event.selection == selection.atoms.CLIPBOARD
                            && event.time.wrapping_sub(timestamp) < 1 << 31 =>
                    {
                        break 'serve "PREEMPTED";
                    }
                    Some(Event::SelectionRequest(event)) => selection.supply(event, &offer)?,
                    Some(_) => {}
                    None => break,
                }
            }
            thread::sleep(Duration::from_millis(3));
        };
        // Destroy only our own window. Never unconditionally clear CLIPBOARD.
        conn.destroy_window(window)?.check()?;
        drop(offer);
        print(reason)?;
        Ok(())
    }
}
