//! The capability declaration a Loom host and its guest trade at startup, in the spirit of
//! Phoenix's `.note.libdiscord` contract: a contract version, the host build, the modules the
//! host requires and the optional capabilities it implements.

/// The contract version this build speaks.
pub const CONTRACT: u32 = 1;

/// What a host implements, as it announces at startup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    contract: u32,
    built: u32,
    required: Vec<String>,
    optional: Vec<String>,
}

impl Capabilities {
    /// A declaration of host contract `contract` at build `built`, requiring `required` and
    /// optionally implementing `optional`.
    #[must_use]
    pub fn new(contract: u32, built: u32, required: &[&str], optional: &[&str]) -> Self {
        Self {
            contract,
            built,
            required: required.iter().map(|name| (*name).to_owned()).collect(),
            optional: optional.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    /// The contract version the host speaks.
    #[must_use]
    pub fn contract(&self) -> u32 {
        self.contract
    }

    /// The host's build number.
    #[must_use]
    pub fn built(&self) -> u32 {
        self.built
    }

    /// The modules the host requires.
    #[must_use]
    pub fn required(&self) -> &[String] {
        &self.required
    }

    /// The optional capabilities the host implements.
    #[must_use]
    pub fn optional(&self) -> &[String] {
        &self.optional
    }

    /// Whether the host implements `name`, as a required module or an optional capability.
    #[must_use]
    pub fn supports(&self, name: &str) -> bool {
        self.required.iter().any(|entry| entry == name)
            || self.optional.iter().any(|entry| entry == name)
    }

    /// The names of `required` the host does not implement.
    #[must_use]
    pub fn missing<'a>(&self, required: &[&'a str]) -> Vec<&'a str> {
        required
            .iter()
            .copied()
            .filter(|name| !self.supports(name))
            .collect()
    }

    /// The declaration as the text a host sends at startup:
    /// `contract=1;built=2;required=A,B;optional=C,D`.
    #[must_use]
    pub fn encode(&self) -> String {
        format!(
            "contract={};built={};required={};optional={}",
            self.contract,
            self.built,
            self.required.join(","),
            self.optional.join(",")
        )
    }

    /// Reads a declaration, or `None` when it has no contract version.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut declaration = Self::default();
        let mut versioned = false;
        for field in text.split(';') {
            let Some((key, value)) = field.split_once('=') else {
                continue;
            };
            match key.trim() {
                "contract" => {
                    declaration.contract = value.trim().parse().ok()?;
                    versioned = true;
                }
                "built" => declaration.built = value.trim().parse().unwrap_or(0),
                "required" => {
                    declaration.required = names_of(value);
                }
                "optional" => {
                    declaration.optional = names_of(value);
                }
                _ => {}
            }
        }
        versioned.then_some(declaration)
    }
}

fn names_of(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}
