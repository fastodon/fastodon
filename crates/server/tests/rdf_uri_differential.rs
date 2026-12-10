use mastodon::vendor::rdf::uri::Uri;

const NIL: &str = "<nil>";

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .into_iter()
    .skip(1)
    .collect()
}

fn show(value: Option<&str>) -> String {
    value.map_or_else(|| NIL.to_owned(), str::to_owned)
}

#[test]
fn components_match_rdf_uri() {
    let rows = rows("rdf_uri_components.tsv");
    assert!(rows.len() > 40, "corpus shrank: {} rows", rows.len());

    for row in &rows {
        let input = &row[0];
        let uri = Uri::new(input);

        assert_eq!(show(uri.scheme()), row[1], "scheme of {input:?}");
        assert_eq!(show(uri.authority()), row[2], "authority of {input:?}");
        assert_eq!(
            show(uri.parts().userinfo.as_deref()),
            row[3],
            "userinfo of {input:?}"
        );
        assert_eq!(show(uri.host()), row[4], "host of {input:?}");
        assert_eq!(
            uri.parts()
                .port
                .map_or_else(|| NIL.to_owned(), |p| p.to_string()),
            row[5],
            "port of {input:?}"
        );
        assert_eq!(show(uri.path()), row[6], "path of {input:?}");
        assert_eq!(show(uri.query()), row[7], "query of {input:?}");
        assert_eq!(show(uri.fragment()), row[8], "fragment of {input:?}");
        assert_eq!(uri.is_absolute().to_string(), row[9], "absolute? {input:?}");
        assert_eq!(uri.to_s(), row[10], "to_s of {input:?}");

        if row[11].starts_with('<') {
            continue;
        }
        assert_eq!(uri.canonicalize().to_s(), row[11], "canonicalize {input:?}");
    }
}

#[test]
fn canonicalize_fixes_the_userinfo_crash() {
    let raised: Vec<&Vec<String>> = rows("rdf_uri_components.tsv")
        .iter()
        .filter(|row| row[11].starts_with('<'))
        .cloned()
        .collect::<Vec<_>>()
        .leak()
        .iter()
        .collect();

    assert!(
        !raised.is_empty(),
        "upstream no longer raises — re-check the fix"
    );
    for row in raised {
        assert_eq!(
            row[11], "<NoMethodError>",
            "unexpected raise for {}",
            row[0]
        );
    }

    assert_eq!(
        Uri::new("http://@example.com/a").canonicalize().to_s(),
        "http://@example.com/a"
    );
}

#[test]
fn join_matches_rdf_uri() {
    let rows = rows("rdf_uri_join.tsv");
    assert!(rows.len() > 150, "corpus shrank: {} rows", rows.len());

    for row in &rows {
        let (base, reference, expected) = (&row[0], &row[1], &row[2]);
        assert_eq!(
            Uri::new(base).join(reference).to_s(),
            *expected,
            "{base:?}.join({reference:?})"
        );
    }
}

#[test]
fn parent_chain_matches_rdf_uri() {
    for row in rows("rdf_uri_parent.tsv") {
        let (input, expected) = (&row[0], &row[1]);
        let mut chain = Vec::new();
        let mut current = Some(Uri::new(input));
        for _ in 0..8 {
            let Some(uri) = current else { break };
            chain.push(uri.to_s());
            current = uri.parent();
        }
        assert_eq!(chain.join(" | "), *expected, "parent chain of {input:?}");
    }
}
