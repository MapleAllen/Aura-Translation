use url::Url;

pub(crate) const TRIAL_PATH: &str = "/v1/trial";

pub(crate) fn parse_bundled_endpoint(value: &str) -> Option<Url> {
    parse_endpoint(value).filter(|endpoint| endpoint.scheme() == "https")
}

pub(crate) fn parse_endpoint(value: &str) -> Option<Url> {
    let value = value.trim();
    let (_, address) = value.split_once("://")?;
    let authority = address.strip_suffix(TRIAL_PATH)?;
    if authority.is_empty()
        || authority.contains(['/', '\\', '@', '?', '#'])
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return None;
    }

    Url::parse(value)
        .ok()
        .filter(|endpoint| endpoint.host().is_some())
}
