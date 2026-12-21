//! Spec: docs/specs/capability-and-platform.md (CTR-PLATFORM-NATIVE-API)
//! Text-only desktop notifications. The composing gateway owns the grant and rate limit.

use super::{
    AvailabilityState, CapabilityDescriptor, CapabilitySupport, DeploymentReadiness,
    DomainCapabilityProvider, ExecutionContext, ProviderDescriptor, Value,
};
use std::sync::OnceLock;

#[cfg(not(all(target_os = "linux", feature = "linux-notifications")))]
const UNAVAILABLE: &str = "UNSUPPORTED_CAPABILITY: Linux notification backend not compiled";
#[cfg(all(target_os = "linux", feature = "linux-notifications"))]
const UNAVAILABLE: &str = "UNSUPPORTED_CAPABILITY: no active Linux notification service";

#[derive(Default)]
pub(super) struct Notifications {
    // The permission engine registers support once, when it composes this gateway.
    supported: OnceLock<bool>,
    #[cfg(all(target_os = "linux", feature = "linux-notifications"))]
    sender: desktop::Sender,
}

impl DomainCapabilityProvider for Notifications {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: "linux.notifications.freedesktop".into(),
            domain_id: self.capability_id().into(),
            implementation: "freedesktop-notifications".into(),
            supported_features: [self.capability_id().into()].into(),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "notifications"
    }

    fn probe(
        &self,
    ) -> (
        CapabilityDescriptor,
        CapabilitySupport,
        AvailabilityState,
        DeploymentReadiness,
    ) {
        let descriptor = CapabilityDescriptor {
            id: self.capability_id().into(),
            category: "os".into(),
            requires_permission: true,
            description: "Desktop notification delivery".into(),
        };
        #[cfg(all(target_os = "linux", feature = "linux-notifications"))]
        let available = self.supported.get() != Some(&false) && desktop::available();
        #[cfg(not(all(target_os = "linux", feature = "linux-notifications")))]
        let available = false;

        if !self.supported.get_or_init(|| available) {
            return (
                descriptor,
                CapabilitySupport::Unsupported {
                    reason: UNAVAILABLE.into(),
                },
                AvailabilityState::Unavailable {
                    reason: UNAVAILABLE.into(),
                },
                DeploymentReadiness::Unknown,
            );
        }
        (
            descriptor,
            CapabilitySupport::Supported {
                backend: "freedesktop-notifications".into(),
            },
            if available {
                AvailabilityState::Available
            } else {
                AvailabilityState::TemporarilyUnavailable {
                    reason: UNAVAILABLE.into(),
                }
            },
            DeploymentReadiness::Ready,
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        _action: &str,
        _args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        #[cfg(all(target_os = "linux", feature = "linux-notifications"))]
        if self.supported.get() == Some(&true) {
            return self.sender.send(_action, _args);
        }
        Err(UNAVAILABLE.into())
    }
}

#[cfg(all(target_os = "linux", feature = "linux-notifications"))]
mod desktop {
    use super::UNAVAILABLE;
    use parking_lot::Mutex;
    use serde::Deserialize;
    use serde_json::{json, Value};
    use std::collections::HashMap;
    use std::future::Future;
    use std::time::{Duration, Instant};
    use zbus::{fdo::DBusProxy, names::OwnedUniqueName, Connection};

    const SERVICE: &str = "org.freedesktop.Notifications";
    const INVALID: &str = "invalid notification action, title or body";
    const FAILED: &str = "notification delivery unconfirmed";

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Message<'a> {
        title: &'a str,
        #[serde(default)]
        body: &'a str,
    }

    impl<'a> Message<'a> {
        fn parse(action: &str, args: &'a Value) -> Result<Self, &'static str> {
            if action != "send" || !args.is_object() {
                return Err(INVALID);
            }
            let msg = Self::deserialize(args).map_err(|_| INVALID)?;
            if msg.title.trim().is_empty()
                || msg.title.len() > 256
                || msg.body.len() > 4096
                || msg.title.contains('\0')
                || msg.body.contains('\0')
            {
                return Err(INVALID);
            }
            Ok(msg)
        }

        async fn notify(
            &self,
            bus: Connection,
            owner: OwnedUniqueName,
        ) -> Result<u32, &'static str> {
            // Freedesktop summaries are plain text. Escape markup in the body.
            let plain = self
                .body
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            let actions: [&str; 0] = [];
            let hints = HashMap::<&str, zbus::zvariant::Value>::new();
            let reply = bus
                .call_method(
                    Some(owner.as_str()),
                    "/org/freedesktop/Notifications",
                    Some(SERVICE),
                    "Notify",
                    &(
                        "Cavetto",
                        0u32,
                        "",
                        self.title,
                        plain,
                        &actions[..],
                        hints,
                        -1i32,
                    ),
                )
                .await
                .map_err(|_| FAILED)?;
            let id = reply.body().deserialize::<u32>().map_err(|_| FAILED)?;
            if id == 0 {
                return Err(FAILED);
            }
            Ok(id)
        }
    }

    // Never autolaunch a bus or a daemon. Resolve the active owner again on every send.
    async fn connect() -> zbus::Result<(Connection, OwnedUniqueName)> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS")
            .ok()
            .filter(|s| s.starts_with("unix:") && !s.contains(';'))
            .ok_or(zbus::Error::Failure(UNAVAILABLE.into()))?;
        let bus = zbus::connection::Builder::address(address.as_str())?
            .build()
            .await?;
        let owner = DBusProxy::new(&bus)
            .await?
            .get_name_owner(SERVICE.try_into()?)
            .await?;
        Ok((bus, owner))
    }

    // One deadline includes opening the socket, authentication and the daemon reply.
    // Dropping the losing future never queues a retry after a timeout or revocation.
    fn bounded<T>(
        budget: Duration,
        operation: impl Future<Output = Result<T, &'static str>>,
    ) -> Result<T, &'static str> {
        async_io::block_on(futures_lite::future::or(operation, async {
            async_io::Timer::after(budget).await;
            Err(FAILED)
        }))
    }

    pub(super) fn available() -> bool {
        bounded(Duration::from_millis(500), async {
            connect().await.map(drop).map_err(|_| UNAVAILABLE)
        })
        .is_ok()
    }

    #[derive(Default)]
    pub(super) struct Sender {
        last_attempt: Mutex<Option<Instant>>,
    }

    impl Sender {
        fn reserve(&self, now: Instant) -> Result<(), &'static str> {
            let mut last = self.last_attempt.lock();
            if last.is_some_and(|t| now.duration_since(t) < Duration::from_secs(1)) {
                return Err("RATE_LIMITED: wait one second between notifications");
            }
            *last = Some(now);
            Ok(())
        }

        pub(super) fn send(&self, action: &str, args: &Value) -> Result<Value, String> {
            let msg = Message::parse(action, args)?;
            self.reserve(Instant::now())?;
            let id = bounded(Duration::from_secs(2), async {
                let (bus, owner) = connect().await.map_err(|_| UNAVAILABLE)?;
                msg.notify(bus, owner).await
            })?;
            Ok(json!({"ok": true, "id": id}))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn accepts_only_bounded_plain_text() {
            let valid = json!({"title": "🌸".repeat(64)});
            assert_eq!(Message::parse("send", &valid).unwrap().body, "");
            assert!(Message::parse("close", &valid).is_err());
            for invalid in [
                json!(["title", "body"]),
                json!({"title": " "}),
                json!({"title": "🌸".repeat(65)}),
                json!({"title": "t", "body": "a".repeat(4097)}),
                json!({"title": "t", "body": "\u{0}"}),
                json!({"title": "t", "body": null}),
                json!({"title": "t", "app_name": "other"}),
            ] {
                assert!(Message::parse("send", &invalid).is_err());
            }
        }

        #[test]
        fn attempts_are_limited_per_gateway_without_queuing() {
            let t = Instant::now();
            let sender = Sender::default();
            assert!(sender.reserve(t).is_ok());
            assert!(sender.reserve(t + Duration::from_millis(999)).is_err());
            assert!(Sender::default().reserve(t).is_ok());
            assert!(sender.reserve(t + Duration::from_secs(1)).is_ok());
        }
    }
}
