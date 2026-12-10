pub fn render(header_tags: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n{header_tags}\n</head>\n</html>\n"
    )
}
