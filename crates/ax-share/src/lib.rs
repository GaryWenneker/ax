pub mod auth;
pub mod config;
pub mod paths;
pub mod providers;
pub mod status;
pub mod sync;

pub use auth::microsoft::{
    auth_status as microsoft_auth_status, clear_tokens as microsoft_clear_tokens, encode_share_id,
    get_access_token, poll_device_flow_once, save_tokens, start_device_flow,
    write_ms_client_id_to_config, DeviceFlowStart, MicrosoftAuthStatus, MicrosoftTokenStore,
};
pub use config::{
    git_token_store_path, load_share_config, load_share_config_for_sync, load_share_config_in,
    migrate_share_token_in, project_config_path, vault_key, write_project_share_config,
    write_project_share_config_in, GithubShareConfig, KeyringVault, OneDriveShareConfig,
    ShareConfig, ShareContentConfig, ShareImportMode, ShareProvider, TokenVault,
    DEFAULT_ONEDRIVE_SHARE_URL,
};
pub use status::{
    load_status as load_share_status, save_status as save_share_status, ShareSyncStatus,
};
pub use sync::{
    open_policy_pool, run_sync, share_config_for_api, share_status_for_api, until_cancelled,
    SyncDirection, SyncRunResult,
};
