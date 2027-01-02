pub(crate) mod apps;
pub mod clis;
pub(crate) mod export;
pub(crate) mod launch;
pub mod overrides;
mod plugins;
pub mod providers;
pub(crate) mod proxy;
mod signin;

#[doc(inline)]
pub use apps::{app_view_url, verified_app_view};
#[doc(inline)]
pub use export::register;
#[doc(inline)]
pub use launch::{HEADERS_ARG, LAUNCH_ARG, run_headers, run_launch};
pub(crate) use launch::launched;
#[doc(inline)]
pub use providers::{
    CLI_PROVIDERS, ProviderMcpCapabilities, SessionRelayMode, all_capabilities, capabilities,
};
#[doc(inline)]
pub use proxy::{OWN_SERVER, PROXY_ARG, run_proxy};
#[doc(inline)]
pub use signin::{cancel_sign_in, sign_in, sign_out};
