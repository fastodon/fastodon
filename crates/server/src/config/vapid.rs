pub fn prepare_env(
    env: &mut super::Env,
    rails_env: super::RailsEnv,
) -> Result<(), crate::vendor::webpush::Error> {
    if !rails_env.is_local()
        || env.contains_key("VAPID_PRIVATE_KEY") && env.contains_key("VAPID_PUBLIC_KEY")
    {
        return Ok(());
    }
    let (private, public) = crate::vendor::webpush::generate_vapid_key_pair()?;
    env.entry("VAPID_PRIVATE_KEY".to_owned()).or_insert(private);
    env.entry("VAPID_PUBLIC_KEY".to_owned()).or_insert(public);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_environments_fill_only_absent_vapid_keys() {
        let mut env = crate::config::Env::new();
        prepare_env(&mut env, crate::config::RailsEnv::Test).unwrap();
        let private = env["VAPID_PRIVATE_KEY"].clone();
        let public = env["VAPID_PUBLIC_KEY"].clone();
        crate::vendor::webpush::VapidKey::from_keys(&public, &private).unwrap();

        let mut partial = crate::config::Env::new();
        partial.insert("VAPID_PRIVATE_KEY".to_owned(), String::new());
        prepare_env(&mut partial, crate::config::RailsEnv::Test).unwrap();
        assert_eq!(partial["VAPID_PRIVATE_KEY"], "");
        assert!(partial.contains_key("VAPID_PUBLIC_KEY"));

        let mut production = crate::config::Env::new();
        prepare_env(&mut production, crate::config::RailsEnv::Production).unwrap();
        assert!(production.is_empty());
    }
}
