//! CLI subcommand `windowsfall keys set|status|delete [NAME]`.
//!
//! Reads secrets strictly from stdin (never from argv, files, or logs) and
//! never echoes or prints secret values. `status` calls `has()`, never `get()`.

use freefall_client_core::secrets::{KNOWN_KEY_NAMES, KeyStore, SecretValue, validate_key_name, zero_string};

pub const KEYS_USAGE: &str = "usage: windowsfall keys <set NAME | status [NAME] | delete NAME>";

/// Pure dispatcher testable with `FakeKeyStore` and injected I/O.
pub fn run(
    args: &[String],
    store: &dyn KeyStore,
    read_secret: &mut dyn FnMut() -> Result<String, String>,
    out: &mut dyn FnMut(String),
    err: &mut dyn FnMut(String),
) -> i32 {
    let Some(cmd) = args.first().map(String::as_str) else {
        err(KEYS_USAGE.into());
        return 2;
    };
    match cmd {
        "set" => {
            if args.len() != 2 {
                err("usage: windowsfall keys set NAME  (the key is read from stdin, never argv)".into());
                return 2;
            }
            let name = &args[1];
            if let Err(e) = validate_key_name(name) {
                err(format!("invalid key name: {e}"));
                return 2;
            }
            let mut raw = match read_secret() {
                Ok(v) => v,
                Err(e) => {
                    err(format!("cannot read key from stdin: {e}"));
                    return 1;
                }
            };
            let parsed = SecretValue::trimmed(&raw);
            zero_string(&mut raw);
            let secret = match parsed {
                Ok(s) => s,
                Err(e) => {
                    err(format!("invalid key value: {e}"));
                    return 2;
                }
            };
            match store.set(name, &secret) {
                Ok(()) => {
                    out(format!("{name}: saved"));
                    0
                }
                Err(e) => {
                    err(format!("cannot save {name}: {e}"));
                    1
                }
            }
        }
        "status" => match args.len() {
            1 => {
                let mut rc = 0;
                for name in KNOWN_KEY_NAMES {
                    match store.has(name) {
                        Ok(true) => out(format!("{name}: present")),
                        Ok(false) => out(format!("{name}: absent")),
                        Err(e) => {
                            err(format!("cannot check {name}: {e}"));
                            rc = 1;
                        }
                    }
                }
                rc
            }
            2 => {
                let name = &args[1];
                if let Err(e) = validate_key_name(name) {
                    err(format!("invalid key name: {e}"));
                    return 2;
                }
                match store.has(name) {
                    Ok(true) => {
                        out(format!("{name}: present"));
                        0
                    }
                    Ok(false) => {
                        out(format!("{name}: absent"));
                        0
                    }
                    Err(e) => {
                        err(format!("cannot check {name}: {e}"));
                        1
                    }
                }
            }
            _ => {
                err("usage: windowsfall keys status [NAME]".into());
                2
            }
        },
        "delete" => {
            if args.len() != 2 {
                err("usage: windowsfall keys delete NAME".into());
                return 2;
            }
            let name = &args[1];
            if let Err(e) = validate_key_name(name) {
                err(format!("invalid key name: {e}"));
                return 2;
            }
            match store.delete(name) {
                Ok(true) => {
                    out(format!("{name}: deleted"));
                    0
                }
                Ok(false) => {
                    out(format!("{name}: absent"));
                    0
                }
                Err(e) => {
                    err(format!("cannot delete {name}: {e}"));
                    1
                }
            }
        }
        "-h" | "--help" | "help" => {
            err(KEYS_USAGE.into());
            0
        }
        _ => {
            err(KEYS_USAGE.into());
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::secrets::FakeKeyStore;

    #[test]
    fn keys_cli_never_prints_values_and_refuses_value_in_argv() {
        let store = FakeKeyStore::new();
        let sample = "sk-cli-never-print-1234567890";
        let mut outs = Vec::new();
        let mut errs = Vec::new();

        // Refuses passing the key on argv.
        let rc = run(
            &["set".into(), "OPENAI_API_KEY".into(), sample.into()],
            &store,
            &mut || Ok(sample.into()),
            &mut |l| outs.push(l),
            &mut |l| errs.push(l),
        );
        assert_eq!(rc, 2);
        assert!(!store.has("OPENAI_API_KEY").unwrap());

        // Set reads from stdin and prints only status.
        let rc = run(
            &["set".into(), "OPENAI_API_KEY".into()],
            &store,
            &mut || Ok(format!("  {sample}\r\n")),
            &mut |l| outs.push(l),
            &mut |l| errs.push(l),
        );
        assert_eq!(rc, 0);
        assert_eq!(outs.last().map(String::as_str), Some("OPENAI_API_KEY: saved"));

        // Status prints present/absent only.
        let rc = run(
            &["status".into()],
            &store,
            &mut || panic!("status must not read stdin"),
            &mut |l| outs.push(l),
            &mut |l| errs.push(l),
        );
        assert_eq!(rc, 0);
        assert!(outs.iter().any(|l| l == "OPENAI_API_KEY: present"));
        assert!(outs.iter().any(|l| l == "ANTHROPIC_API_KEY: absent"));

        // Delete removes the key.
        let rc = run(
            &["delete".into(), "OPENAI_API_KEY".into()],
            &store,
            &mut || panic!("delete must not read stdin"),
            &mut |l| outs.push(l),
            &mut |l| errs.push(l),
        );
        assert_eq!(rc, 0);
        assert_eq!(outs.last().map(String::as_str), Some("OPENAI_API_KEY: deleted"));
        assert!(!store.has("OPENAI_API_KEY").unwrap());

        let combined = outs.join("\n") + "\n" + &errs.join("\n");
        assert!(!combined.contains(sample), "CLI output leaked key: {combined}");
    }
}
