//! Thread-safe shared service container for action execution (**RFC-0002 §4.2**).
//!
//! Provides [`AppContext`], a `Send + Sync` type-map holding shared application services
//! (such as database pools, SSH clients, or configuration stores) accessed by
//! [`Action`](crate::action::Action) implementations via [`AppContext::service`].

use crate::action::error::AppError;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// Internal type-erased service entry retaining the Rust type name for diagnostics.
#[derive(Clone)]
struct ServiceEntry {
    type_name: &'static str,
    instance: Arc<dyn Any + Send + Sync>,
}

/// Thread-safe (`Send + Sync`) type-map container holding shared application services
/// (**RFC-0002 §4.2**).
///
/// Services are registered once during application bootstrap (via [`AppContext::with_service`],
/// [`AppContext::with_arc_service`], or [`AppContext::insert`]) and subsequently accessed
/// lock-free by any [`Action`](crate::action::Action) across both TUI and CLI modes via
/// [`AppContext::service`] or [`AppContext::service_arc`].
///
/// Cloning an [`AppContext`] is cheap and shares the same underlying [`Arc`] service
/// instances across clones.
///
/// # Example
///
/// ```rust
/// use nyrui_core::action::AppContext;
///
/// struct Config {
///     endpoint: String,
/// }
///
/// let ctx = AppContext::new().with_service(Config {
///     endpoint: "https://api.example.com".to_owned(),
/// });
///
/// let cfg = ctx.service::<Config>().expect("Config registered");
/// assert_eq!(cfg.endpoint, "https://api.example.com");
/// ```
#[derive(Clone, Default)]
pub struct AppContext {
    services: HashMap<TypeId, ServiceEntry>,
}

impl AppContext {
    /// Creates an empty [`AppContext`] with no registered services.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self {
            services: HashMap::new(),
        }
    }

    /// Builder-style helper that registers `service` under its concrete type `S` and
    /// returns `self`.
    ///
    /// If a service of type `S` was already registered, it is replaced.
    #[must_use]
    pub fn with_service<S: Send + Sync + 'static>(mut self, service: S) -> Self {
        self.insert(service);
        self
    }

    /// Builder-style helper that registers an existing [`Arc<S>`] under type `S` without
    /// double-wrapping it in another [`Arc`].
    ///
    /// If a service of type `S` was already registered, it is replaced.
    #[must_use]
    pub fn with_arc_service<S: Send + Sync + 'static>(mut self, service: Arc<S>) -> Self {
        self.insert_arc(service);
        self
    }

    /// Registers `service` under its concrete type `S`, wrapping it in an [`Arc`].
    ///
    /// Returns the previously registered [`Arc<S>`] if one existed.
    pub fn insert<S: Send + Sync + 'static>(&mut self, service: S) -> Option<Arc<S>> {
        self.insert_arc(Arc::new(service))
    }

    /// Registers an existing [`Arc<S>`] under type `S`.
    ///
    /// Returns the previously registered [`Arc<S>`] if one existed.
    pub fn insert_arc<S: Send + Sync + 'static>(&mut self, service: Arc<S>) -> Option<Arc<S>> {
        let prev = self.services.insert(
            TypeId::of::<S>(),
            ServiceEntry {
                type_name: std::any::type_name::<S>(),
                instance: service,
            },
        );
        prev.and_then(|entry| Arc::downcast::<S>(entry.instance).ok())
    }

    /// Retrieves a shared reference to the registered service of type `S`, if present.
    #[inline]
    #[must_use]
    pub fn service<S: Send + Sync + 'static>(&self) -> Option<&S> {
        self.services
            .get(&TypeId::of::<S>())
            .and_then(|entry| entry.instance.downcast_ref::<S>())
    }

    /// Retrieves a cloned [`Arc<S>`] handle to the registered service of type `S`, if present.
    ///
    /// Useful when an action needs to move a shared service handle into a spawned background
    /// task with `'static` bounds.
    #[inline]
    #[must_use]
    pub fn service_arc<S: Send + Sync + 'static>(&self) -> Option<Arc<S>> {
        self.services
            .get(&TypeId::of::<S>())
            .and_then(|entry| Arc::downcast::<S>(Arc::clone(&entry.instance)).ok())
    }

    /// Retrieves a shared reference to service `S`, returning an [`AppError`] if it has
    /// not been registered in this context.
    pub fn require_service<S: Send + Sync + 'static>(&self) -> Result<&S, AppError> {
        self.service::<S>().ok_or_else(|| {
            AppError::external(format!(
                "missing required service `{}` in AppContext",
                std::any::type_name::<S>()
            ))
        })
    }

    /// Returns `true` if a service of type `S` is registered in this context.
    #[inline]
    #[must_use]
    pub fn contains<S: Send + Sync + 'static>(&self) -> bool {
        self.services.contains_key(&TypeId::of::<S>())
    }

    /// Returns the number of registered services.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.services.len()
    }

    /// Returns `true` if no services are registered.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.services.is_empty()
    }
}

impl fmt::Debug for AppContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut names: Vec<&'static str> = self
            .services
            .values()
            .map(|entry| entry.type_name)
            .collect();
        names.sort_unstable();
        f.debug_struct("AppContext")
            .field("services", &names)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CounterService(AtomicUsize);
    struct NameService(String);

    #[test]
    fn register_lookup_and_replace_services() {
        let mut ctx = AppContext::new()
            .with_service(CounterService(AtomicUsize::new(1)))
            .with_service(NameService("primary".to_owned()));

        assert_eq!(ctx.len(), 2);
        assert!(!ctx.is_empty());
        assert!(ctx.contains::<CounterService>());
        assert!(ctx.contains::<NameService>());
        assert!(!ctx.contains::<u64>());

        let counter = ctx.service::<CounterService>().expect("CounterService");
        assert_eq!(counter.0.fetch_add(1, Ordering::SeqCst), 1);

        let arc_counter = ctx
            .service_arc::<CounterService>()
            .expect("CounterService arc");
        assert_eq!(arc_counter.0.load(Ordering::SeqCst), 2);

        let prev = ctx
            .insert(NameService("secondary".to_owned()))
            .expect("previous NameService");
        assert_eq!(prev.0, "primary");
        assert_eq!(
            ctx.service::<NameService>().expect("NameService").0,
            "secondary"
        );
    }

    #[test]
    fn require_service_reports_missing_type() {
        let ctx = AppContext::new();
        let err = ctx
            .require_service::<NameService>()
            .err()
            .expect("missing service error");
        assert_eq!(err.exit_code(), 1);
        assert!(err.to_string().contains("NameService"));
    }

    #[test]
    fn debug_lists_registered_service_type_names() {
        let ctx = AppContext::new().with_service(NameService("demo".to_owned()));
        let dbg = format!("{ctx:?}");
        assert!(dbg.contains("AppContext"));
        assert!(dbg.contains("NameService"));
    }
}
