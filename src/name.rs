//! The working name of this tool, in one place. It is also the package's name in `Cargo.toml`.

macro_rules! name { () => { "ravust" } }
/// `var!("OFF")` is the environment variable `RAVUST_OFF`.
macro_rules! var { ($rest:literal) => { concat!("RAVUST_", $rest) } }

pub const NAME: &str = name!();
/// Start of all our environment variables.
pub const PREFIX: &str = var!("");
/// Our folder in the output of a build.
pub const FOLDER: &str = concat!(".", name!());

#[cfg(test)]
mod tests {
    #[test]
    fn one_name() {
        assert_eq!(super::NAME, env!("CARGO_PKG_NAME"));
        assert_eq!(super::PREFIX, format!("{}_", super::NAME.to_uppercase()));
    }
}
