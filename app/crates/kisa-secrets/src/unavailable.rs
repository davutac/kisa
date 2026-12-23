/// What to tell the user when the credential store cannot be used.
pub fn credential_storage_message() -> &'static str {
    if cfg!(target_os = "linux") {
        linux_credential_storage_message(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref())
    } else {
        "Secure credential storage is unavailable on this device"
    }
}

/// Names the store the user's desktop comes with. `current_desktop` is `XDG_CURRENT_DESKTOP`.
pub fn linux_credential_storage_message(current_desktop: Option<&str>) -> &'static str {
    if is_kde(current_desktop) {
        "Kisa needs an unlocked KWallet for secure credential storage. Configure or unlock KWallet, then restart Kisa."
    } else {
        "Kisa needs an unlocked Secret Service provider, such as GNOME Keyring, for secure credential storage. Install or unlock it, then restart Kisa."
    }
}

pub(crate) fn is_kde(current_desktop: Option<&str>) -> bool {
    current_desktop
        .unwrap_or_default()
        .split(':')
        .map(|desktop| desktop.trim().to_lowercase())
        .any(|desktop| desktop == "kde" || desktop.starts_with("plasma"))
}
