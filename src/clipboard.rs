use gtk::gdk::prelude::DisplayExt;

pub fn copy_text(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("The transcript is empty".to_owned());
    }

    let display = gtk::gdk::Display::default()
        .ok_or_else(|| "The desktop clipboard is unavailable".to_owned())?;
    display.clipboard().set_text(text);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::copy_text;

    #[test]
    fn empty_text_is_not_copied() {
        assert_eq!(
            copy_text(" \n\t"),
            Err("The transcript is empty".to_owned())
        );
    }
}
