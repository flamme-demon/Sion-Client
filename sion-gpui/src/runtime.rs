//! The last backend owner may be a task finishing on the runtime itself.
//! Explicit app shutdown flushes state and stops media first; dropping this
//! owner must then stop Tokio without blocking one of its worker threads.
pub struct Runtime(Option<tokio::runtime::Runtime>);

impl Runtime {
    pub fn new(runtime: tokio::runtime::Runtime) -> Self {
        Self(Some(runtime))
    }
}
impl std::ops::Deref for Runtime {
    type Target = tokio::runtime::Runtime;
    fn deref(&self) -> &Self::Target {
        self.0.as_ref().expect("runtime actif")
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn last_backend_owner_can_finish_on_an_async_worker() {
        let runtime = super::Runtime::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap(),
        );
        // Tokio's blocking Runtime::drop panics here. Backend debounce tasks
        // and voice cleanup can be the last owner after the GPUI window closes.
        drop(runtime);
    }
}
