// A Bluetooth or Wi-Fi connection that broke off comes back by itself: a few
// tries with growing pauses, then it is over. Between the tries the worker
// sleeps on its deadline like for every other timer; nothing is polled.
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use caruspex_i18n::l;
use caruspex_link::elm327::PROTOCOL_ORDER_WITHOUT_CAN;
use serde_json::json;

use super::{Job, Worker};
use crate::rows::ConnectRoute;
use crate::texts::args;

/// Milliseconds before each try. Somebody who walked around the car is back
/// within the first two, an adapter that lost its power within the others.
pub(super) const PAUSES_MS: [u64; 4] = [2_000, 5_000, 15_000, 40_000];
/// A connection that came back by itself and breaks off again this soon is
/// left alone, or a bad link would go on and off for ever.
const STEADY_AFTER: Duration = Duration::from_secs(60);

/// The way back to an adapter that went away.
pub(super) struct Reconnect {
    route: ConnectRoute,
    pub(super) protocol_order: String,
    /// How many tries were made.
    tries: usize,
}

impl Job {
    /// Jobs that open a way to the car themselves (or look for one): they
    /// take the place of the automatic tries.
    pub(super) fn opens_something(&self) -> bool {
        matches!(
            self,
            Job::OpenSerial { .. }
                | Job::OpenTcp { .. }
                | Job::OpenDemo
                | Job::OpenEnet { .. }
                | Job::OpenDcan { .. }
                | Job::OpenCan { .. }
                | Job::ScanBle { .. }
                | Job::OpenBle { .. }
                | Job::OpenReplay { .. }
                | Job::OpenRemembered { .. }
                | Job::OpenTransport { .. }
                | Job::OpenKkl { .. }
                | Job::ScanAllEcus { .. }
                | Job::KklCableCheck(_)
                | Job::KklFirstTest(_)
                | Job::ScanBmw { .. }
                | Job::ClearBmwUnit { .. }
        )
    }
}

impl Worker {
    /// The way back, if the connection that just broke off is one that may
    /// come back by itself: Bluetooth and Wi-Fi. A cable is plugged in by
    /// hand, and a reason the car's side gave (a second program) would only
    /// come again. Called while the driver still knows its protocol.
    pub(super) fn way_back(&mut self) -> Option<Reconnect> {
        let steady = self.came_back.is_none_or(|at| at.elapsed() >= STEADY_AFTER);
        if !matches!(self.route.kind.as_str(), "ble" | "tcp")
            || !steady
            || self.truck_connected()
            || self.elm.lost_reason().is_some()
        {
            return None;
        }
        let mut route = self.route.clone();
        let protocol = self.elm.protocol_id();
        if protocol != '0' {
            route.protocol = protocol.to_string();
        }
        Some(Reconnect {
            route,
            protocol_order: if self.never_over_can {
                // Its VIN was read over the K-line. A quiet adapter must not
                // lead to CAN on the way back.
                PROTOCOL_ORDER_WITHOUT_CAN.to_string()
            } else {
                self.protocol_order.clone()
            },
            tries: 0,
        })
    }

    /// Waits for the next try, or gives up after the last one.
    pub(super) fn plan_reconnect(&mut self, plan: Reconnect) {
        let Some(&pause) = self.reconnect_pauses.get(plan.tries) else {
            let text = l(
                "Der Adapter ist nicht wieder aufgetaucht. Bitte von Hand neu verbinden.",
                "The adapter did not come back. Please connect again by hand.",
            );
            self.log(text);
            self.emit("closed", json!({ "lost": text }));
            #[cfg(target_os = "android")]
            crate::android::bind_wifi(false);
            return;
        };
        self.log(args(
            l(
                "Neuer Verbindungsversuch in %1 Sekunden.",
                "Trying to connect again in %1 seconds.",
            ),
            &[&pause.div_ceil(1000)],
        ));
        self.reconnect = Some(plan);
        self.reconnect_timer.set_interval(pause);
        self.reconnect_timer.start();
    }

    /// Somebody connects or disconnects by hand.
    pub(super) fn forget_reconnect(&mut self) {
        self.reconnect_timer.stop();
        self.reconnect = None;
        self.came_back = None;
    }

    /// After a panic, perhaps in the middle of a quiet try: what it set for
    /// itself would swallow every later error and cut every later job short.
    pub(super) fn abandon_try(&mut self) {
        self.forget_reconnect();
        self.quiet = None;
        self.coming_back = false;
        self.prefer_protocol.clear();
        self.set_trying(false);
    }

    /// One try. Quiet: the interface already knows that the connection is
    /// lost, a failed try only goes into the log.
    pub(super) fn reconnect_tick(&mut self) {
        self.reconnect_timer.stop();
        let Some(mut plan) = self.reconnect.take() else {
            return;
        };
        self.set_trying(true);
        self.coming_back = true;
        self.quiet = Some(None);
        self.prefer_protocol = plan.route.protocol.clone();
        self.open_route(&plan.route, &plan.protocol_order);
        let error = self.quiet.take().flatten();
        self.prefer_protocol.clear();
        self.coming_back = false;
        // A job that wants the connection for itself cut the try short.
        let cut_short = self.interrupted();
        self.set_trying(false);
        if self.elm.connected() {
            self.came_back = Some(Instant::now());
            return;
        }
        if cut_short {
            return;
        }
        if let Some(error) = error {
            self.log(error);
        }
        plan.tries += 1;
        self.plan_reconnect(plan);
    }

    /// While a try runs, `WorkerHandle::send` may cut it short. Lowering the
    /// flag happens under the same lock, so it never hits the job after it.
    fn set_trying(&mut self, on: bool) {
        let mut trying = self.trying.lock().unwrap_or_else(|e| e.into_inner());
        *trying = on;
        if !on {
            self.interrupt.store(false, Ordering::SeqCst);
        }
    }
}
