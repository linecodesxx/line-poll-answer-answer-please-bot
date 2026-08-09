pub fn command_name(text: &str) -> Option<&str> {
    let first_part = text.split_whitespace().next()?;
    first_part.split('@').next()
}
