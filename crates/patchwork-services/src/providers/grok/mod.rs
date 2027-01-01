//! Grok Build CLI discovery, ACP probing, sign-in, model catalog, and account details.

pub mod acp;
pub mod cli;
pub mod login;
pub mod models;
pub mod probe;
pub mod usage;

#[doc(inline)]
pub use cli::{MIN_VERSION, grok_bin, home, info, is_older_than_minimum, command as cli_command};
#[doc(inline)]
pub use login::{LoginFlow, LoginSession, sign_out, start_login};
#[doc(inline)]
pub use models::{is_third_party_model, parse_model_state};
#[doc(inline)]
pub use probe::{
    AcpProbe, GrokAccount, ThirdPartyAccess, account_details, account_identity, account_plan, auth,
    auth_required, billing, check_model_access, client_info, configured_model,
    invalidate_probe_cache, model_context_window, models, models_in, profile_signed_in, signed_in,
};
