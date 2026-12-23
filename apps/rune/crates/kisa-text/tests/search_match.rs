use kisa_text::search_match::{to_contains_pattern, to_fts_match_query};

fn query(text: &str) -> Option<String> {
    to_fts_match_query(text)
}

#[test]
fn makes_every_word_a_prefix_so_matches_arrive_while_typing() {
    assert_eq!(
        query("invoice march").as_deref(),
        Some(r#""invoice"* "march"*"#)
    );
}

#[test]
fn splits_an_address_the_way_the_tokenizer_stored_it() {
    assert_eq!(
        query("test@gmail.com").as_deref(),
        Some(r#""test gmail com"*"#)
    );
}

#[test]
fn quotes_text_that_would_otherwise_be_read_as_fts_syntax() {
    assert_eq!(
        query(r#"re: "urgent" (again)"#).as_deref(),
        Some(r#""re"* "urgent"* "again"*"#)
    );
}

#[test]
fn gives_no_query_when_nothing_tokenizable_is_left() {
    assert_eq!(query("   "), None);
    assert_eq!(query("-*^"), None);
}

#[test]
fn contains_pattern_matches_the_value_anywhere() {
    assert_eq!(
        to_contains_pattern("jane@example.com"),
        "%jane@example.com%"
    );
}

#[test]
fn contains_pattern_escapes_the_wildcards_a_user_can_type() {
    assert_eq!(to_contains_pattern("50%_off"), r"%50\%\_off%");
}
