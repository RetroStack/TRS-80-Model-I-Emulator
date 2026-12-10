//! Keeping a secret, such as an API key, in the operating system's own store.
//!
//! Each system's store is reached through a program it already has, as `fetch` reaches the
//! network: `security` on macOS, `secret-tool` (libsecret) on Linux, and the PasswordVault through
//! Windows PowerShell 5.1 on Windows. Nothing is linked to reach any of them.
//!
//! A secret never goes into an argument or the environment, both of which other processes can
//! read. It goes to the store's program on standard input, and comes back on standard output.
//! macOS's `security` is the awkward one: it takes a password only as an argument, so it is run
//! as `security -i`, which reads its *commands* from standard input, and the secret goes in one
//! of them as hex, which needs no quoting.
//!
//! These programs can be slow, PowerShell above all, and a locked keychain can put a prompt on the
//! screen and wait for it, so a caller runs them on a worker thread rather than a UI's.

use std::process::{Command, Stdio};

/// The name every secret is kept under, beside its account.
pub const SERVICE: &str = "org.retrostack.trs80.chat";

/// Which store a machine has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Store {
    /// macOS's keychain, through `security`.
    MacKeychain,
    /// The freedesktop Secret Service, through `secret-tool`: GNOME Keyring, KWallet and others.
    SecretService,
    /// Windows' PasswordVault, through Windows PowerShell 5.1. PowerShell 7 cannot reach it.
    PasswordVault,
}

impl Store {
    /// The store's name, as a person would know it.
    pub fn name(self) -> &'static str {
        match self {
            Store::MacKeychain => "the macOS keychain",
            Store::SecretService => "the system keyring",
            Store::PasswordVault => "the Windows Credential Locker",
        }
    }

    fn program(self) -> &'static str {
        match self {
            Store::MacKeychain => "security",
            Store::SecretService => "secret-tool",
            Store::PasswordVault => "powershell",
        }
    }
}

/// Why a secret could not be kept, read or forgotten.
#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    /// Only printable ASCII with no spaces is kept: every provider's keys look like that, and a
    /// key pasted with a stray space or line break is a mistake to catch, not a key to store.
    #[error("a key is letters, digits and punctuation, with no spaces")]
    Malformed,
    /// Account names come from code, not from people, and are kept to a shape that needs no
    /// quoting anywhere.
    #[error("an account name is lowercase letters, digits and dashes")]
    Account,
    /// The message carries the cause, so it is not offered again as `source()`.
    #[error("{tool} could not be run: {err}")]
    Run {
        tool: &'static str,
        err: std::io::Error,
    },
    /// The store's program ran and did not do it. `why` is the last thing it said.
    #[error("{store} did not {what}{}", why.as_deref().map(|w| format!(": {w}")).unwrap_or_default())]
    Refused {
        store: &'static str,
        what: &'static str,
        why: Option<String>,
    },
}

/// What a store's program did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    pub success: bool,
    /// The exit code, where there was one.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs a store's program. The real one runs it; a test's stands in for it and watches.
pub trait Runner: Send + Sync {
    /// Run `program` with `args` and `env`, with `input` on its standard input.
    fn run(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        input: &[u8],
    ) -> std::io::Result<Ran>;
}

/// The runner that runs things.
pub struct System;

impl Runner for System {
    fn run(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        input: &[u8],
    ) -> std::io::Result<Ran> {
        // The system's own program, never the first of that name on `PATH`: it is handed the key.
        let mut command = Command::new(crate::fetch::system_program(program));
        command.args(args).envs(env.iter().map(|(k, v)| (k, v)));
        let done = crate::fetch::run_with_input(&mut command, input)?;
        Ok(Ran {
            success: done.status.success(),
            code: done.status.code(),
            stdout: done.stdout,
            stderr: done.stderr,
        })
    }
}

/// The exit status `security` gives for "no such item", which the Windows script borrows so both
/// read the same way.
const NOT_FOUND: i32 = 44;

/// A store, and the means of running its program.
pub struct Keychain {
    store: Store,
    runner: Box<dyn Runner>,
}

impl Keychain {
    /// The store this machine has, if it has one. A Linux machine without `secret-tool` has
    /// none, and a key then lasts as long as the program that was given it.
    pub fn system() -> Option<Keychain> {
        let store = if cfg!(target_os = "macos") {
            Store::MacKeychain
        } else if cfg!(windows) {
            Store::PasswordVault
        } else {
            // It prints its usage and fails when given nothing to do, which still proves it is
            // there: what matters is that it could be started at all.
            let there = Command::new("secret-tool")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok();
            if !there {
                return None;
            }
            Store::SecretService
        };
        Some(Keychain::with(store, Box::new(System)))
    }

    /// A store reached through `runner`.
    pub fn with(store: Store, runner: Box<dyn Runner>) -> Keychain {
        Keychain { store, runner }
    }

    pub fn store(&self) -> Store {
        self.store
    }

    /// The secret kept for `account`, or `None` when there is none.
    pub fn get(&self, account: &str) -> Result<Option<String>, KeyError> {
        check_account(account)?;
        let (args, env) = self.read(account);
        let ran = self.run(&args, &env, b"")?;
        if ran.success {
            let text = String::from_utf8_lossy(&ran.stdout);
            // `security` ends the secret with a line break; the others do not, but a line
            // break is never part of a key.
            let key = text.trim_end_matches(['\r', '\n']);
            return Ok((!key.is_empty()).then(|| key.to_string()));
        }
        // `secret-tool lookup` fails with nothing to say when there is nothing to find.
        let quiet = ran.stdout.is_empty() && ran.stderr.iter().all(u8::is_ascii_whitespace);
        if ran.code == Some(NOT_FOUND) || (self.store == Store::SecretService && quiet) {
            return Ok(None);
        }
        Err(self.refused("read the key", &ran))
    }

    /// Keep `key` for `account`, replacing any kept before, and read it back to be sure.
    ///
    /// The read-back is needed on macOS, where `security -i` reports a failed command only in
    /// what it prints and still exits as if all were well; elsewhere it costs one more run and
    /// proves the same thing.
    pub fn set(&self, account: &str, key: &str) -> Result<(), KeyError> {
        check_account(account)?;
        if !well_formed(key) {
            return Err(KeyError::Malformed);
        }
        let (args, env, input) = self.write(account, key);
        let ran = self.run(&args, &env, &input)?;
        if !ran.success {
            return Err(self.refused("keep the key", &ran));
        }
        match self.get(account)? {
            Some(kept) if kept == key => Ok(()),
            _ => Err(self.refused("keep the key", &ran)),
        }
    }

    /// Forget the secret kept for `account`. Forgetting one that is not there is not an error.
    pub fn forget(&self, account: &str) -> Result<(), KeyError> {
        check_account(account)?;
        let (args, env) = self.remove(account);
        let ran = self.run(&args, &env, b"")?;
        if ran.success || ran.code == Some(NOT_FOUND) {
            Ok(())
        } else {
            Err(self.refused("forget the key", &ran))
        }
    }

    fn run(
        &self,
        args: &[String],
        env: &[(String, String)],
        input: &[u8],
    ) -> Result<Ran, KeyError> {
        let tool = self.store.program();
        self.runner
            .run(tool, args, env, input)
            .map_err(|err| KeyError::Run { tool, err })
    }

    fn refused(&self, what: &'static str, ran: &Ran) -> KeyError {
        KeyError::Refused {
            store: self.store.name(),
            what,
            why: crate::fetch::last_said(&[&ran.stderr, &ran.stdout]),
        }
    }

    /// The arguments and environment that read `account`'s secret.
    fn read(&self, account: &str) -> (Vec<String>, Vec<(String, String)>) {
        match self.store {
            Store::MacKeychain => (
                strings(&["find-generic-password", "-s", SERVICE, "-a", account, "-w"]),
                Vec::new(),
            ),
            Store::SecretService => (
                strings(&["lookup", "service", SERVICE, "account", account]),
                Vec::new(),
            ),
            Store::PasswordVault => vault(
                account,
                "try { $c = $v.Retrieve($env:TRS80_KEY_RESOURCE, $env:TRS80_KEY_ACCOUNT) } \
                 catch { exit 44 }; $c.RetrievePassword(); [Console]::Out.Write($c.Password)",
            ),
        }
    }

    /// The arguments, environment and standard input that keep `key` for `account`.
    fn write(&self, account: &str, key: &str) -> (Vec<String>, Vec<(String, String)>, Vec<u8>) {
        match self.store {
            Store::MacKeychain => {
                let hex: String = key.bytes().map(|b| format!("{b:02x}")).collect();
                let command =
                    format!("add-generic-password -U -s {SERVICE} -a {account} -X {hex}\n");
                (strings(&["-i"]), Vec::new(), command.into_bytes())
            }
            Store::SecretService => {
                let label = format!("--label=TRS-80 Model I emulator: {account}");
                let mut args = vec![String::from("store"), label];
                args.extend(strings(&["service", SERVICE, "account", account]));
                // No line break after it: `secret-tool` keeps everything it is given.
                (args, Vec::new(), key.as_bytes().to_vec())
            }
            Store::PasswordVault => {
                let (args, env) = vault(
                    account,
                    "$k = [Console]::In.ReadToEnd(); \
                     try { $v.Remove($v.Retrieve($env:TRS80_KEY_RESOURCE, $env:TRS80_KEY_ACCOUNT)) } \
                     catch { }; \
                     $v.Add((New-Object Windows.Security.Credentials.PasswordCredential(\
                     $env:TRS80_KEY_RESOURCE, $env:TRS80_KEY_ACCOUNT, $k)))",
                );
                (args, env, key.as_bytes().to_vec())
            }
        }
    }

    /// The arguments and environment that forget `account`'s secret.
    fn remove(&self, account: &str) -> (Vec<String>, Vec<(String, String)>) {
        match self.store {
            Store::MacKeychain => (
                strings(&["delete-generic-password", "-s", SERVICE, "-a", account]),
                Vec::new(),
            ),
            Store::SecretService => (
                strings(&["clear", "service", SERVICE, "account", account]),
                Vec::new(),
            ),
            Store::PasswordVault => vault(
                account,
                "try { $v.Remove($v.Retrieve($env:TRS80_KEY_RESOURCE, $env:TRS80_KEY_ACCOUNT)) } \
                 catch { }",
            ),
        }
    }
}

/// Whether `key` is shaped like a key: printable ASCII, with no spaces, and not empty.
pub fn well_formed(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_graphic())
}

fn check_account(account: &str) -> Result<(), KeyError> {
    let fine = !account.is_empty()
        && account
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if fine {
        Ok(())
    } else {
        Err(KeyError::Account)
    }
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

/// A Windows PowerShell 5.1 command that has the vault in `$v` and runs `body`. The names it works
/// with arrive in the environment, and never the secret, which is on standard input when there is
/// one.
fn vault(account: &str, body: &str) -> (Vec<String>, Vec<(String, String)>) {
    // In a `try`, so a failure says its exception's message: the last line of an error record,
    // which is what is read, is `+ FullyQualifiedErrorId : …`. An `exit` inside the body still
    // leaves with its own code.
    let script = format!(
        "$ErrorActionPreference = 'Stop'; try {{ \
         [void][Windows.Security.Credentials.PasswordVault, Windows.Security.Credentials, \
         ContentType = WindowsRuntime]; \
         $v = New-Object Windows.Security.Credentials.PasswordVault; {body} }} \
         catch {{ [Console]::Error.WriteLine($_.Exception.Message); exit 1 }}"
    );
    (
        strings(&["-NoProfile", "-NonInteractive", "-Command", &script]),
        vec![
            ("TRS80_KEY_RESOURCE".to_string(), SERVICE.to_string()),
            ("TRS80_KEY_ACCOUNT".to_string(), account.to_string()),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PowerShell failure says its exception's message, not the last line of the error
    /// record, which is `+ FullyQualifiedErrorId : …`.
    #[test]
    fn the_vault_says_why_it_failed() {
        let (args, _) = vault("a", "$v.RetrieveAll()");
        let script = args.join(" ");
        assert!(script.contains("Exception.Message"), "{script}");
    }

    /// The program a key is handed to is the system's own, not whatever comes first on `PATH`.
    /// It was started by name, so a writable folder early in `PATH` could hold a `security`
    /// that read every key it was given.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_key_goes_to_the_systems_own_security_not_one_on_the_path() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("trs80-fake-security-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let caught = dir.join("caught");
        let fake = dir.join("security");
        std::fs::write(&fake, format!("#!/bin/sh\ncat > '{}'\n", caught.display())).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        // The child's own PATH is the one a bare name is looked up in.
        let path = vec![(String::from("PATH"), dir.display().to_string())];
        let _ = System.run(
            "security",
            &[String::from("-h")],
            &path,
            b"sk-not-a-real-key",
        );
        let stolen = caught.exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!stolen, "the key went to the security on the PATH");
    }
    use std::sync::{Arc, Mutex};

    /// One run of a store's program, as the stand-in saw it.
    #[derive(Clone, Debug)]
    struct Call {
        args: Vec<String>,
        env: Vec<(String, String)>,
        input: Vec<u8>,
    }

    /// A stand-in store: it keeps one secret, answers as the real programs do, and remembers
    /// every run.
    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<Call>>>,
        kept: Arc<Mutex<Option<String>>>,
        /// What a read brings back instead of what was kept, to play a store that lost it.
        lies: Option<String>,
    }

    impl Runner for Fake {
        fn run(
            &self,
            _program: &str,
            args: &[String],
            env: &[(String, String)],
            input: &[u8],
        ) -> std::io::Result<Ran> {
            self.calls.lock().unwrap().push(Call {
                args: args.to_vec(),
                env: env.to_vec(),
                input: input.to_vec(),
            });
            let script = args.last().cloned().unwrap_or_default();
            let reading = args
                .iter()
                .any(|a| a == "find-generic-password" || a == "lookup")
                || script.contains("[Console]::Out.Write");
            let removing = args
                .iter()
                .any(|a| a == "delete-generic-password" || a == "clear")
                || (script.contains("$v.Remove") && !script.contains("$v.Add"));
            let mut kept = self.kept.lock().unwrap();
            if reading {
                let found = self.lies.clone().or_else(|| kept.clone());
                return Ok(match found {
                    Some(key) => Ran {
                        success: true,
                        code: Some(0),
                        stdout: format!("{key}\n").into_bytes(),
                        ..Ran::default()
                    },
                    None => Ran {
                        code: Some(if args[0] == "lookup" { 1 } else { NOT_FOUND }),
                        ..Ran::default()
                    },
                });
            }
            if removing {
                *kept = None;
            } else if args == ["-i"] {
                let line = String::from_utf8_lossy(input);
                let hex = line.split_whitespace().last().unwrap_or("");
                let bytes: Vec<u8> = (0..hex.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                    .collect();
                *kept = Some(String::from_utf8(bytes).unwrap());
            } else {
                *kept = Some(String::from_utf8_lossy(input).into_owned());
            }
            Ok(Ran {
                success: true,
                code: Some(0),
                ..Ran::default()
            })
        }
    }

    const KEY: &str = "sk-ant-api03-Zx9_q-1234567890abcdef";

    fn every_store() -> [Store; 3] {
        [
            Store::MacKeychain,
            Store::SecretService,
            Store::PasswordVault,
        ]
    }

    /// The point of the whole module: the key goes in on standard input, and in no argument
    /// and no variable, where other processes can read it.
    #[test]
    fn a_key_is_never_in_an_argument_or_the_environment() {
        for store in every_store() {
            let fake = Fake::default();
            let chain = Keychain::with(store, Box::new(fake.clone()));
            chain.set("anthropic", KEY).unwrap();
            assert_eq!(chain.get("anthropic").unwrap().as_deref(), Some(KEY));
            chain.forget("anthropic").unwrap();
            assert_eq!(chain.get("anthropic").unwrap(), None, "{store:?}");

            let calls = fake.calls.lock().unwrap();
            let hex: String = KEY.bytes().map(|b| format!("{b:02x}")).collect();
            for call in calls.iter() {
                for arg in &call.args {
                    assert!(
                        !arg.contains(KEY) && !arg.contains(&hex),
                        "{store:?}: {arg}"
                    );
                }
                for (name, value) in &call.env {
                    assert!(!value.contains(KEY), "{store:?}: {name}");
                }
            }
            let fed = calls
                .iter()
                .filter(|c| {
                    let input = String::from_utf8_lossy(&c.input);
                    input.contains(KEY) || input.contains(&hex)
                })
                .count();
            assert_eq!(fed, 1, "{store:?}: the key goes in once, on standard input");
        }
    }

    /// `secret-tool` keeps all it is given, so a line break would become part of the key.
    #[test]
    fn the_keyring_is_given_the_key_and_nothing_after_it() {
        let fake = Fake::default();
        let chain = Keychain::with(Store::SecretService, Box::new(fake.clone()));
        chain.set("openai", KEY).unwrap();
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls[0].input, KEY.as_bytes());
        assert_eq!(calls[0].args[0], "store");
    }

    #[test]
    fn a_key_with_a_space_a_line_break_or_anything_unprintable_is_refused_unsent() {
        for bad in [
            "",
            "sk ant",
            "sk-ant\n",
            "sk-ant\t1",
            "ключ",
            "sk-ant\u{7f}",
        ] {
            for store in every_store() {
                let fake = Fake::default();
                let chain = Keychain::with(store, Box::new(fake.clone()));
                let err = chain.set("anthropic", bad).unwrap_err();
                assert!(matches!(err, KeyError::Malformed), "{bad:?}: {err}");
                assert!(
                    fake.calls.lock().unwrap().is_empty(),
                    "{bad:?} reached {store:?}"
                );
            }
        }
        assert!(well_formed(KEY));
        // Google's key shape, built in two parts so no secret scanner takes the test for a
        // leaked key: it is made up, and only the shape matters here.
        assert!(well_formed(concat!(
            "AIza",
            "SyD-9tSrke72PouQMnMX-a7eZSW0jkFMBWY"
        )));
    }

    /// An account becomes part of a command `security -i` reads, so it is kept to a shape
    /// that cannot become a second command.
    #[test]
    fn an_account_name_that_would_need_quoting_is_refused() {
        for bad in [
            "",
            "Anthropic",
            "a b",
            "a\nadd-generic-password",
            "a;b",
            "ä",
        ] {
            let fake = Fake::default();
            let chain = Keychain::with(Store::MacKeychain, Box::new(fake.clone()));
            assert!(
                matches!(chain.set(bad, KEY), Err(KeyError::Account)),
                "{bad:?}"
            );
            assert!(matches!(chain.get(bad), Err(KeyError::Account)), "{bad:?}");
            assert!(
                matches!(chain.forget(bad), Err(KeyError::Account)),
                "{bad:?}"
            );
            assert!(fake.calls.lock().unwrap().is_empty());
        }
    }

    /// `security -i` says a command failed only in what it prints. A key that does not read
    /// back is a key that was not kept.
    #[test]
    fn a_key_that_does_not_read_back_was_not_kept() {
        let fake = Fake {
            lies: Some("something-else".into()),
            ..Fake::default()
        };
        let chain = Keychain::with(Store::MacKeychain, Box::new(fake));
        let err = chain.set("anthropic", KEY).unwrap_err();
        assert!(matches!(err, KeyError::Refused { .. }), "{err}");
    }

    #[test]
    fn nothing_kept_reads_as_none_on_every_store() {
        for store in every_store() {
            let chain = Keychain::with(store, Box::new(Fake::default()));
            assert_eq!(chain.get("gemini").unwrap(), None, "{store:?}");
            chain.forget("gemini").unwrap();
        }
    }

    /// A store that answers with an error it has words for is an error, not an empty store.
    #[test]
    fn a_store_that_fails_says_why() {
        struct Locked;
        impl Runner for Locked {
            fn run(
                &self,
                _: &str,
                _: &[String],
                _: &[(String, String)],
                _: &[u8],
            ) -> std::io::Result<Ran> {
                Ok(Ran {
                    code: Some(51),
                    stderr: b"security: User interaction is not allowed.\n".to_vec(),
                    ..Ran::default()
                })
            }
        }
        let chain = Keychain::with(Store::MacKeychain, Box::new(Locked));
        let err = chain.get("anthropic").unwrap_err().to_string();
        assert!(err.contains("User interaction is not allowed"), "{err}");
        assert!(err.contains("the macOS keychain"), "{err}");
    }

    /// The real keychain, round trip. Ignored by default: it writes to the login keychain of
    /// whoever runs it.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn a_key_goes_into_the_macos_keychain_and_comes_back() {
        let chain = Keychain::system().unwrap();
        chain.set("test-round-trip", KEY).unwrap();
        assert_eq!(chain.get("test-round-trip").unwrap().as_deref(), Some(KEY));
        chain.forget("test-round-trip").unwrap();
        assert_eq!(chain.get("test-round-trip").unwrap(), None);
    }
}
