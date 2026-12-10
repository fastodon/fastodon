use std::collections::{BTreeMap, HashMap};

use sha2::{Digest, Sha256};

use super::term::{Statement, Term};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DumpError {
    MaxCallsExceeded(usize),
    WriterError(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaxCallsExceeded(pub usize);

const DEFAULT_MAX_CALLS: usize = 40;

#[derive(Debug, Clone, Default)]
struct IdentifierIssuer {
    prefix: String,
    counter: usize,
    issued: Vec<(String, String)>,
    index: HashMap<String, usize>,
}

impl IdentifierIssuer {
    fn new(prefix: &str) -> Self {
        IdentifierIssuer {
            prefix: prefix.to_owned(),
            counter: 0,
            issued: Vec::new(),
            index: HashMap::new(),
        }
    }

    fn issue_identifier(&mut self, node: &str) -> String {
        if let Some(position) = self.index.get(node) {
            return self.issued[*position].1.clone();
        }
        let identifier = format!("{}{}", self.prefix, self.counter);
        self.counter += 1;
        self.index.insert(node.to_owned(), self.issued.len());
        self.issued.push((node.to_owned(), identifier.clone()));
        identifier
    }

    fn identifier(&self, node: &str) -> Option<String> {
        self.index.get(node).map(|p| self.issued[*p].1.clone())
    }

    fn issued_nodes(&self) -> Vec<String> {
        self.issued.iter().map(|(node, _)| node.clone()).collect()
    }
}

fn hexdigest(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    crate::vendor::hex::lower(&digest)
}

struct NormalizationState {
    bnode_to_statements: Vec<(String, Vec<Statement>)>,
    bnode_index: HashMap<String, usize>,
    hash_to_bnodes: BTreeMap<String, Vec<String>>,
    canonical_issuer: IdentifierIssuer,
    max_calls: Option<usize>,
    total_calls: usize,
}

impl NormalizationState {
    fn new() -> Self {
        NormalizationState {
            bnode_to_statements: Vec::new(),
            bnode_index: HashMap::new(),
            hash_to_bnodes: BTreeMap::new(),
            canonical_issuer: IdentifierIssuer::new("c14n"),
            max_calls: None,
            total_calls: 0,
        }
    }

    fn add_statement(&mut self, node: &str, statement: &Statement) {
        let position = match self.bnode_index.get(node) {
            Some(position) => *position,
            None => {
                self.bnode_index
                    .insert(node.to_owned(), self.bnode_to_statements.len());
                self.bnode_to_statements.push((node.to_owned(), Vec::new()));
                self.bnode_to_statements.len() - 1
            }
        };
        let statements = &mut self.bnode_to_statements[position].1;
        if !statements.iter().any(|existing| existing == statement) {
            statements.push(statement.clone());
        }
    }

    fn statements_for(&self, node: &str) -> &[Statement] {
        match self.bnode_index.get(node) {
            Some(position) => &self.bnode_to_statements[*position].1,
            None => &[],
        }
    }

    fn add_bnode_hash(&mut self, node: &str, hash: String) {
        let entry = self.hash_to_bnodes.entry(hash).or_default();
        if !entry.iter().any(|existing| existing == node) {
            entry.push(node.to_owned());
        }
    }

    fn hash_first_degree_quads(&self, node: &str) -> String {
        let mut nquads: Vec<String> = self
            .statements_for(node)
            .iter()
            .map(|statement| {
                let replace = |term: &Term| -> Term {
                    match term {
                        Term::Node(id) if id == node => Term::node("a"),
                        Term::Node(_) => Term::node("z"),
                        other => other.clone(),
                    }
                };
                Statement::new(
                    replace(&statement.subject),
                    replace(&statement.predicate),
                    replace(&statement.object),
                    statement.graph_name.as_ref().map(replace),
                )
                .to_nquads()
            })
            .collect();
        nquads.sort();
        hexdigest(&nquads.concat())
    }

    fn hash_related_node(
        &self,
        related: &str,
        statement: &Statement,
        issuer: &IdentifierIssuer,
        position: &str,
    ) -> String {
        let mut input = position.to_owned();
        if position != "g" {
            input.push_str(&statement.predicate.to_ntriples());
        }
        match self
            .canonical_issuer
            .identifier(related)
            .or_else(|| issuer.identifier(related))
        {
            Some(identifier) => input.push_str(&format!("_:{identifier}")),
            None => input.push_str(&self.hash_first_degree_quads(related)),
        }
        hexdigest(&input)
    }

    fn hash_n_degree_quads(
        &mut self,
        node: &str,
        issuer: &IdentifierIssuer,
    ) -> Result<(String, IdentifierIssuer), MaxCallsExceeded> {
        if let Some(max_calls) = self.max_calls {
            if self.total_calls >= max_calls {
                return Err(MaxCallsExceeded(self.total_calls));
            }
        }
        self.total_calls += 1;

        let mut hn: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for statement in self.statements_for(node).to_vec() {
            let positions: [(&str, Option<&Term>); 4] = [
                ("s", Some(&statement.subject)),
                ("p", Some(&statement.predicate)),
                ("o", Some(&statement.object)),
                ("g", statement.graph_name.as_ref()),
            ];
            for (position, term) in positions {
                let Some(Term::Node(id)) = term else { continue };
                if id == node {
                    continue;
                }
                let hash = self.hash_related_node(id, &statement, issuer, position);
                let entry = hn.entry(hash).or_default();
                if !entry.iter().any(|existing| existing == id) {
                    entry.push(id.clone());
                }
            }
        }

        let mut data_to_hash = String::new();
        let mut issuer = issuer.clone();

        for (hash, list) in hn {
            let mut chosen_path = String::new();
            let mut chosen_issuer: Option<IdentifierIssuer> = None;
            data_to_hash.push_str(&hash);

            for permutation in permutations(&list) {
                let mut issuer_copy = issuer.clone();
                let mut path = String::new();
                let mut recursion_list: Vec<String> = Vec::new();

                for related in &permutation {
                    if self.canonical_issuer.identifier(related).is_some() {
                        let identifier = self.canonical_issuer.issue_identifier(related);
                        path.push_str(&format!("_:{identifier}"));
                    } else {
                        if issuer_copy.identifier(related).is_none() {
                            recursion_list.push(related.clone());
                        }
                        let identifier = issuer_copy.issue_identifier(related);
                        path.push_str(&format!("_:{identifier}"));
                    }
                    if !chosen_path.is_empty() && path.len() >= chosen_path.len() {
                        break;
                    }
                }

                for related in &recursion_list {
                    let (result, returned) = self.hash_n_degree_quads(related, &issuer_copy)?;
                    let identifier = issuer_copy.issue_identifier(related);
                    path.push_str(&format!("_:{identifier}"));
                    path.push_str(&format!("<{result}>"));
                    issuer_copy = returned;
                    if !chosen_path.is_empty()
                        && path.len() >= chosen_path.len()
                        && path > chosen_path
                    {
                        break;
                    }
                }

                if chosen_path.is_empty() || path < chosen_path {
                    chosen_path = path;
                    chosen_issuer = Some(issuer_copy);
                }
            }

            data_to_hash.push_str(&chosen_path);
            if let Some(chosen) = chosen_issuer {
                issuer = chosen;
            }
        }

        Ok((hexdigest(&data_to_hash), issuer))
    }
}

fn permutations(list: &[String]) -> Vec<Vec<String>> {
    if list.is_empty() {
        return vec![Vec::new()];
    }
    let mut result = Vec::new();
    let mut indices: Vec<usize> = (0..list.len()).collect();
    let mut used = vec![false; list.len()];
    let mut current: Vec<usize> = Vec::new();
    fn walk(
        length: usize,
        used: &mut Vec<bool>,
        current: &mut Vec<usize>,
        out: &mut Vec<Vec<usize>>,
    ) {
        if current.len() == length {
            out.push(current.clone());
            return;
        }
        for index in 0..length {
            if used[index] {
                continue;
            }
            used[index] = true;
            current.push(index);
            walk(length, used, current, out);
            current.pop();
            used[index] = false;
        }
    }
    let mut index_permutations = Vec::new();
    walk(list.len(), &mut used, &mut current, &mut index_permutations);
    indices.clear();
    for permutation in index_permutations {
        result.push(permutation.into_iter().map(|i| list[i].clone()).collect());
    }
    result
}

pub fn canonicalize(
    dataset: &[Statement],
    max_calls_multiplier: Option<usize>,
) -> Result<Vec<Statement>, MaxCallsExceeded> {
    let mut state = NormalizationState::new();

    for statement in dataset {
        for term in statement.terms() {
            if let Term::Node(id) = term {
                state.add_statement(&id.clone(), statement);
            }
        }
    }

    let nodes: Vec<String> = state
        .bnode_to_statements
        .iter()
        .map(|(node, _)| node.clone())
        .collect();
    for node in &nodes {
        let hash = state.hash_first_degree_quads(node);
        state.add_bnode_hash(node, hash);
    }

    let single_hashes: Vec<String> = state
        .hash_to_bnodes
        .iter()
        .filter(|(_, list)| list.len() == 1)
        .map(|(hash, _)| hash.clone())
        .collect();
    for hash in single_hashes {
        let node = state.hash_to_bnodes[&hash][0].clone();
        state.canonical_issuer.issue_identifier(&node);
        state.hash_to_bnodes.remove(&hash);
    }

    state.max_calls = Some(nodes.len() * max_calls_multiplier.unwrap_or(DEFAULT_MAX_CALLS));
    let shared_hashes: Vec<String> = state.hash_to_bnodes.keys().cloned().collect();
    for hash in shared_hashes {
        let identifier_list = state.hash_to_bnodes[&hash].clone();
        let mut hash_path_list: Vec<(String, IdentifierIssuer)> = Vec::new();

        for identifier in identifier_list {
            if state.canonical_issuer.issued_nodes().contains(&identifier) {
                continue;
            }
            let mut temporary_issuer = IdentifierIssuer::new("b");
            temporary_issuer.issue_identifier(&identifier);
            hash_path_list.push(state.hash_n_degree_quads(&identifier, &temporary_issuer)?);
        }

        hash_path_list.sort_by(|left, right| left.0.cmp(&right.0));
        for (_, issuer) in hash_path_list {
            for node in issuer.issued_nodes() {
                state.canonical_issuer.issue_identifier(&node);
            }
        }
    }

    let mut out = Vec::with_capacity(dataset.len());
    for statement in dataset {
        if !statement.has_blank_nodes() {
            out.push(statement.clone());
            continue;
        }
        let relabel = |term: &Term| -> Term {
            match term {
                Term::Node(id) => Term::Node(
                    state
                        .canonical_issuer
                        .identifier(id)
                        .unwrap_or_else(|| id.clone()),
                ),
                other => other.clone(),
            }
        };
        out.push(Statement::new(
            relabel(&statement.subject),
            relabel(&statement.predicate),
            relabel(&statement.object),
            statement.graph_name.as_ref().map(relabel),
        ));
    }
    Ok(out)
}

pub fn dump(dataset: &[Statement]) -> Result<String, DumpError> {
    if let Some(invalid) = dataset
        .iter()
        .find(|statement| !statement.is_valid_strict())
    {
        return Err(DumpError::WriterError(format!(
            "Statement {} is invalid",
            invalid.to_nquads().trim_end()
        )));
    }

    let canonical =
        canonicalize(dataset, None).map_err(|error| DumpError::MaxCallsExceeded(error.0))?;
    let mut lines: Vec<String> = canonical.iter().map(Statement::to_nquads).collect();
    lines.sort();
    Ok(lines.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permutations_start_with_the_identity() {
        let list = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let all = permutations(&list);
        assert_eq!(all.len(), 6);
        assert_eq!(all[0], list);
    }

    #[test]
    fn a_single_blank_node_becomes_c14n0() {
        let statements = vec![
            Statement::new(
                Term::node("x"),
                Term::iri("https://a.example/p"),
                Term::plain_literal("v"),
                None,
            ),
            Statement::new(
                Term::iri("https://a.example/s"),
                Term::iri("https://a.example/q"),
                Term::node("x"),
                None,
            ),
        ];
        let dumped = dump(&statements).expect("canonicalizes");
        assert_eq!(
            dumped,
            "<https://a.example/s> <https://a.example/q> _:c14n0 .\n\
             _:c14n0 <https://a.example/p> \"v\" .\n"
        );
    }
}
