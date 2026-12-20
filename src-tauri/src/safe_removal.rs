//! Internal safe-removal foundation. There is no Tauri command or OS removal
//! adapter here. Native operations take leases so a future removal reservation
//! can be exclusive, including when an IPC waiter goes away before its worker.

use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GateError {
    Unavailable,
    RemovalPending,
    ActiveWork,
}

#[derive(Default)]
struct State {
    active: usize,
    removal_reserved: bool,
}

struct ActivityGate {
    state: Mutex<State>,
}

impl ActivityGate {
    const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                active: 0,
                removal_reserved: false,
            }),
        }
    }

    fn begin(&self) -> Result<Activity<'_>, GateError> {
        let mut state = self.state.lock().map_err(|_| GateError::Unavailable)?;
        if state.removal_reserved {
            return Err(GateError::RemovalPending);
        }
        state.active = state.active.checked_add(1).ok_or(GateError::Unavailable)?;
        Ok(Activity(self))
    }

    // Deliberately uncallable from IPC. The pure review below is exercised
    // synthetically until the platform evidence adapters are complete.
    #[cfg_attr(not(test), allow(dead_code))]
    fn reserve(&self) -> Result<RemovalReservation<'_>, GateError> {
        let mut state = self.state.lock().map_err(|_| GateError::Unavailable)?;
        if state.removal_reserved {
            return Err(GateError::RemovalPending);
        }
        if state.active != 0 {
            return Err(GateError::ActiveWork);
        }
        state.removal_reserved = true;
        Ok(RemovalReservation(self))
    }
}

static WORK: ActivityGate = ActivityGate::new();

/// Owned by the actual task/session, not a UI state flag. Keep it through the
/// last write, cleanup, or native handoff. Multiple ordinary tasks may coexist.
pub(crate) struct Activity<'a>(&'a ActivityGate);
impl Drop for Activity<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state.lock() {
            // No poisoned gate may subsequently admit an exclusive request.
            state.active -= 1;
        }
    }
}

pub(crate) fn activity() -> Result<Activity<'static>, String> {
    WORK.begin().map_err(|reason| {
        match reason {
            GateError::RemovalPending => "Wait for safe removal to finish.",
            _ => "Storage activity tracking is unavailable.",
        }
        .into()
    })
}

#[cfg_attr(not(test), allow(dead_code))]
struct RemovalReservation<'a>(&'a ActivityGate);
impl Drop for RemovalReservation<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state.lock() {
            state.removal_reserved = false;
        }
    }
}

// No deserialization, device API calls, or executor route. A platform
// adapter must gather independent, complete observations before this can be
// used. Neither drive inventory strings nor renderer input constitute proof.
#[cfg_attr(not(test), allow(dead_code))]
mod review {
    use super::{ActivityGate, GateError, RemovalReservation};
    use std::time::{Duration, Instant};

    const REVIEW_TTL: Duration = Duration::from_secs(30);

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(super) enum Identity {
        Windows {
            volume_guid: [u8; 16],
            device_instance: String,
            disk_interface: String,
            arrival_generation: u64,
        },
        Linux {
            mount_namespace: u64,
            mount_id: u64,
            major: u32,
            minor: u32,
            bus_owner: String,
            drive_object: String,
            time_detected: u64,
        },
    }

    impl Identity {
        fn usable(&self) -> bool {
            match self {
                Self::Windows {
                    volume_guid,
                    device_instance,
                    disk_interface,
                    arrival_generation,
                } => {
                    *volume_guid != [0; 16]
                        && !device_instance.is_empty()
                        && !disk_interface.is_empty()
                        && *arrival_generation != 0
                }
                Self::Linux {
                    mount_namespace,
                    mount_id,
                    major,
                    bus_owner,
                    drive_object,
                    time_detected,
                    ..
                } => {
                    *mount_namespace != 0
                        && *mount_id != 0
                        && *major != 0
                        && bus_owner.starts_with(':')
                        && drive_object
                            .strip_prefix("/org/freedesktop/UDisks2/drives/")
                            .is_some_and(|name| !name.is_empty())
                        && *time_detected != 0
                }
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(super) struct Observation {
        pub(super) identity: Identity,
        pub(super) mount: String,
        pub(super) complete_topology: bool,
        pub(super) local: bool,
        pub(super) removable: bool,
        pub(super) system_device: bool,
        pub(super) physical_devices: u32,
        pub(super) volumes: u32,
        pub(super) mounted_paths: u32,
        pub(super) other_device_affected: bool,
    }

    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Refusal {
        UnprovenScope,
        Stale,
        Busy(GateError),
    }

    impl Observation {
        fn eligible(&self) -> Result<(), Refusal> {
            if !self.identity.usable()
                || self.mount.is_empty()
                || !self.complete_topology
                || !self.local
                || !self.removable
                || self.system_device
                || self.physical_devices != 1
                || self.volumes != 1
                || self.mounted_paths != 1
                || self.other_device_affected
            {
                return Err(Refusal::UnprovenScope);
            }
            Ok(())
        }
    }

    pub(super) struct Review {
        observation: Observation,
        issued: Instant,
    }

    impl Review {
        pub(super) fn new(observation: Observation) -> Result<Self, Refusal> {
            observation.eligible()?;
            Ok(Self {
                observation,
                issued: Instant::now(),
            })
        }

        // Consume the native review even on refusal. Revalidate under the
        // exclusive reservation and keep it for the whole future decision.
        pub(super) fn recheck<'a>(
            self,
            gate: &'a ActivityGate,
            observe: impl FnOnce() -> Result<Observation, Refusal>,
        ) -> Result<RemovalReservation<'a>, Refusal> {
            if self.issued.elapsed() > REVIEW_TTL {
                return Err(Refusal::Stale);
            }
            let reservation = gate.reserve().map_err(Refusal::Busy)?;
            let current = observe()?;
            current.eligible()?;
            if current != self.observation || self.issued.elapsed() > REVIEW_TTL {
                return Err(Refusal::Stale);
            }
            Ok(reservation)
        }

        #[cfg(test)]
        pub(super) fn expired_for_fixture(mut self) -> Self {
            self.issued -= REVIEW_TTL + Duration::from_secs(1);
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActivityGate, GateError,
        review::{Identity, Observation, Refusal, Review},
    };
    use std::sync::mpsc;

    fn linux() -> Observation {
        Observation {
            identity: Identity::Linux {
                mount_namespace: 3,
                mount_id: 70,
                major: 8,
                minor: 17,
                bus_owner: ":1.3".into(),
                drive_object: "/org/freedesktop/UDisks2/drives/Sample".into(),
                time_detected: 512,
            },
            mount: "/media/user/Example".into(),
            complete_topology: true,
            local: true,
            removable: true,
            system_device: false,
            physical_devices: 1,
            volumes: 1,
            mounted_paths: 1,
            other_device_affected: false,
        }
    }

    fn windows() -> Observation {
        Observation {
            identity: Identity::Windows {
                volume_guid: [1; 16],
                device_instance: "device1".into(),
                disk_interface: "interface1".into(),
                arrival_generation: 7,
            },
            mount: "E:\\".into(),
            ..linux()
        }
    }

    #[test]
    fn production_lease_is_visible_to_the_shared_gate() {
        let activity = super::activity().unwrap();
        assert!(matches!(super::WORK.reserve(), Err(GateError::ActiveWork)));
        drop(activity);
        assert!(super::WORK.reserve().is_ok());
    }

    #[test]
    fn refuses_incomplete_or_collateral_scope() {
        for denied in [
            Observation {
                complete_topology: false,
                ..linux()
            },
            Observation {
                local: false,
                ..linux()
            },
            Observation {
                removable: false,
                ..linux()
            },
            Observation {
                system_device: true,
                ..windows()
            },
            Observation {
                physical_devices: 2,
                ..windows()
            },
            Observation {
                volumes: 2,
                ..windows()
            },
            Observation {
                mounted_paths: 2,
                ..linux()
            },
            Observation {
                other_device_affected: true,
                ..linux()
            },
        ] {
            assert!(matches!(Review::new(denied), Err(Refusal::UnprovenScope)));
        }
    }

    #[test]
    fn refuses_hotplug_reassignment_and_service_restart() {
        let gate = ActivityGate::new();
        let mut changed = windows();
        if let Identity::Windows {
            ref mut arrival_generation,
            ..
        } = changed.identity
        {
            *arrival_generation += 1;
        }
        assert!(matches!(
            Review::new(windows())
                .unwrap()
                .recheck(&gate, || Ok(changed)),
            Err(Refusal::Stale)
        ));
        let mut changed = linux();
        if let Identity::Linux {
            ref mut bus_owner, ..
        } = changed.identity
        {
            *bus_owner = ":1.4".into();
        }
        assert!(matches!(
            Review::new(linux()).unwrap().recheck(&gate, || Ok(changed)),
            Err(Refusal::Stale)
        ));
        assert!(gate.begin().is_ok());
    }

    #[test]
    fn refuses_expired_review_before_observing() {
        let gate = ActivityGate::new();
        let expired = Review::new(linux()).unwrap().expired_for_fixture();
        assert!(matches!(
            expired.recheck(&gate, || panic!("expired review ran a probe")),
            Err(Refusal::Stale)
        ));
    }

    #[test]
    fn worker_lease_outlives_request_waiter() {
        let gate = ActivityGate::new();
        let activity = gate.begin().unwrap();
        let (finish, finished) = mpsc::channel();
        std::thread::scope(|threads| {
            threads.spawn(move || {
                let _activity = activity;
                let _ = finished.recv();
            });
            assert!(matches!(
                Review::new(linux())
                    .unwrap()
                    .recheck(&gate, || panic!("busy gate ran a probe")),
                Err(Refusal::Busy(GateError::ActiveWork))
            ));
            finish.send(()).unwrap();
        });
        assert!(
            Review::new(linux())
                .unwrap()
                .recheck(&gate, || Ok(linux()))
                .is_ok()
        );
    }

    #[test]
    fn no_new_work_through_recheck_and_reservation() {
        let gate = ActivityGate::new();
        let lease = Review::new(linux())
            .unwrap()
            .recheck(&gate, || {
                assert!(matches!(gate.begin(), Err(GateError::RemovalPending)));
                Ok(linux())
            })
            .unwrap();
        assert!(matches!(gate.begin(), Err(GateError::RemovalPending)));
        drop(lease);
        assert!(gate.begin().is_ok());
    }
}
