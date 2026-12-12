# Sign-in methods

Every Apiferry server has email and password sign-in. An admin can add three more, in
**Settings → Sign-in methods**: single sign-on, a company directory, and two-step codes
(which each person turns on for themselves).

A forgotten password needs no email server: an admin approves the request and tells the person a
one-time code. See [Forgot your password?](teams.md#forgot-your-password).

## Single sign-on (OpenID Connect)

One integration works with any OpenID Connect provider: Google Workspace, Microsoft Entra ID
(Office 365), Okta, Keycloak, Authentik, Zitadel and others.

1. At your provider, register Apiferry as a **web application** and add the redirect URI shown
   in Settings → Sign-in methods. It is `https://<your Apiferry address>/api/sso/callback`.
2. In Apiferry, fill in:
   - **Issuer URL**: for example `https://accounts.google.com`, or
     `https://login.microsoftonline.com/<tenant id>/v2.0`, or
     `https://<your org>.okta.com`. Apiferry reads `/.well-known/openid-configuration` from it.
   - **Client ID** and **Client secret** from the registration. The secret stays on the server
     and is never shown again.
   - **Allowed email domains**: for example `company.com`. Leave it empty to allow any.
   - **Make accounts on first sign-in**: when it is off, only people an admin already added can
     sign in.
   - **Passwords too**: when it is off, everyone uses single sign-on. Admins can still sign in
     with their password, so a broken provider setup can't lock you out.
   - **Public address**: the address people open Apiferry at. Leave it empty to use the
     browser's address. Set it when Apiferry is behind a proxy that changes the host.
3. Turn on **Single sign-on** and save. The sign-in screen now shows "Sign in with ...".

How it works: the authorization code flow with PKCE and a nonce. The ID token comes straight
from the provider's token endpoint over TLS, so it is not signature-checked again (OpenID
Connect Core 3.1.3.7). Its issuer, audience, expiry, nonce and `email_verified` are checked.
Only accounts with a verified email get in. The session reaches the app through a one-time
code that works once, within 2 minutes.

Google and Microsoft only send people back to an HTTPS address (or `localhost`). A server
reached only by a LAN IP address keeps using passwords or the directory.

The desktop app works too: it opens the provider in its own window and comes back to itself.

## Company directory (LDAP or Active Directory)

People sign in with their directory username (or email) and password. Apiferry checks the
password with an LDAP *simple bind* and makes the Apiferry account on first sign-in, when
that is allowed.

- **Directory address**: `ldaps://dc.company.local` (port 636) or
  `ldap://dc.company.local:389`. Use `ldaps://` unless the directory is on the same machine:
  a plain `ldap://` bind sends the password unencrypted.
- **Bind name**: how a login becomes a name the directory accepts. `{user}` is replaced by
  what the person typed (before the `@`):
  - Active Directory: `{user}@company.local`
  - OpenLDAP and others: `uid={user},ou=people,dc=company,dc=local`
- **Email domain**: added to usernames to make the Apiferry account's email, for example
  `company.com`.
- **Accept a self-signed certificate**: for an internal directory with its own certificate.

Local passwords keep working beside the directory: Apiferry tries the local account first.
An empty password is always refused, because many directories accept it as an "anonymous" bind.

## Two-step sign-in (authenticator codes)

Each person can turn it on in **Account → Two-step sign-in**:

1. **Set up** shows a key. Add it to an authenticator app such as Google Authenticator,
   Microsoft Authenticator, 1Password or Bitwarden. On a phone, **Open in app** does it in one tap.
2. Type the 6-digit code the app shows, then **Turn on**.

From then on, signing in with a password also asks for a code. Codes follow RFC 6238
(30 seconds, SHA-1, 6 digits) and each one works once. Someone who lost their phone can
ask an admin, who turns it off in **Users**. Single sign-on skips it, because the provider
has its own two-step sign-in.
