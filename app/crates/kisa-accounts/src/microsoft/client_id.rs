/// Kisa's registration with Microsoft Entra: the Application (client) ID of a public client.
/// Microsoft only issues tokens to a registered app, so without one its sign-in is not offered.
/// It is not a secret, but it belongs to whoever builds Kisa, so it comes from the build's
/// environment (`MAIN_VITE_MICROSOFT_CLIENT_ID`) rather than the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicrosoftClientId(String);

impl MicrosoftClientId {
    /// A client ID is a GUID; anything else is not put in a URL.
    pub fn parse(configured: Option<&str>) -> Option<Self> {
        let id = configured?.trim();
        let groups: Vec<&str> = id.split('-').collect();
        let is_guid = groups.iter().map(|group| group.len()).eq([8, 4, 4, 4, 12])
            && groups
                .iter()
                .all(|group| group.bytes().all(|byte| byte.is_ascii_hexdigit()));

        is_guid.then(|| Self(id.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}
