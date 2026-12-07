#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Picture {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) luma: Vec<u8>,
}

impl Picture {
    #[must_use]
    pub(crate) fn gray(width: usize, height: usize, luma: Vec<u8>) -> Self {
        Self {
            width,
            height,
            luma,
        }
    }
}

#[must_use]
pub(crate) fn read_code(frame: &Picture) -> Option<String> {
    if frame.luma.len() < frame.width * frame.height {
        return None;
    }
    let mut prepared =
        rqrr::PreparedImage::prepare_from_greyscale(frame.width, frame.height, |x, y| {
            frame.luma[y * frame.width + x]
        });
    prepared
        .detect_grids()
        .into_iter()
        .find_map(|grid| grid.decode().ok().map(|(_, text)| text))
}

#[must_use]
pub(crate) fn pairing_link(text: &str) -> Option<(String, String)> {
    let (base, query) = text.trim().split_once("/pair?")?;
    let host = base
        .strip_prefix("http://")
        .or_else(|| base.strip_prefix("https://"))?;
    if host.is_empty() || host.contains('/') {
        return None;
    }
    let code = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("code="))?;
    let plain = !code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plain.then(|| (base.to_string(), code.to_string()))
}
