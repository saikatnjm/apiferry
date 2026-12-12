//! The short message an admin copies for someone they add to the team: where to get the app,
//! the server's address and how to get in. Shared by the desktop and browser apps so both say
//! the same thing.

/// The install page (links to every download, and the one-line installers).
pub const INSTALL_PAGE: &str = "https://saikatnjm.github.io/apiferry/install.html";

/// How the person gets in.
pub enum Access<'a> {
    /// An account was made for them with a temporary password.
    Account { email: &'a str, password: &'a str },
    /// They join with an invite link and choose their own password.
    Invite { link: &'a str },
}

/// "Join the X team on Apiferry…" with numbered steps. `server` is the address teammates use
/// (the team URL, not localhost).
pub fn message(team: Option<&str>, server: &str, access: Access) -> String {
    let server = server.trim().trim_end_matches('/');
    let team = team.map(str::trim).filter(|t| !t.is_empty());
    let head = match team {
        Some(t) => format!("Join the {t} team on Apiferry, the API client we use (free, works like Postman)."),
        None => "Join our team on Apiferry, the API client we use (free, works like Postman).".to_string(),
    };
    let last = match access {
        Access::Account { email, password } => format!(
            "4. Sign in with {email} and the temporary password {password}\n   You choose your own password right after."
        ),
        Access::Invite { link } => format!(
            "4. Open this invite link to make your account and join: {link}\n   Then sign in in the app with that email and password."
        ),
    };
    format!(
        "{head}\n\n\
         1. Install it (skip if you have it): {INSTALL_PAGE}\n\
         2. Open it and choose Team server. Already using it? Workspaces menu > Add a team server.\n\
         3. Server address: {server}\n\
         {last}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_and_invite_messages() {
        let m = message(Some("mnt-dev"), "http://10.0.0.5:8080/", Access::Account { email: "a@x.test", password: "pw-123" });
        assert!(m.starts_with("Join the mnt-dev team"));
        for s in [INSTALL_PAGE, "Server address: http://10.0.0.5:8080\n", "a@x.test", "pw-123"] {
            assert!(m.contains(s), "{s}");
        }
        let m = message(None, "http://h:8080", Access::Invite { link: "http://h:8080/join/abc" });
        assert!(m.starts_with("Join our team") && m.contains("http://h:8080/join/abc"));
    }
}
