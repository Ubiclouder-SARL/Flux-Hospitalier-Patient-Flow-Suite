//! Outbound email for the demo/prospect funnel.
//!
//! Two messages leave the building when a hospital asks for a demo: one to the
//! prospect carrying its generated credentials, and one to the internal team
//! inbox announcing the new lead. Both follow the conventions already used by
//! the sibling website (`EntrepriseHarnessWebsite/server.js`):
//!
//!  - sender is `"Flux Hospitalier" <SMTP_USER>`,
//!  - `Reply-To` is the prospect's own address, so a reply lands in the inbox
//!    that asked,
//!  - the team recipient is `LEAD_TO_EMAIL` (default `info@ubiclouder.com`),
//!  - port 465 is implicit TLS (`AsyncSmtpTransport::relay`), port 587 is
//!    STARTTLS (`starttls_relay`), any other port is left plain and the
//!    operator owns the transport.
//!
//! Credentials are generated per hospital and travel only in the email; the
//! registry never stores them, so a failed send leaves the prospect row with
//! `email_error` set and an operator can retry by hand.

use chrono::{DateTime, Utc};
use lettre::message::{Mailbox, Message};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::AsyncSmtpTransport;
use lettre::{AsyncTransport, Tokio1Executor};

use crate::config::Config;

/// One generated account, as it appears in the email body.
#[derive(Clone)]
pub struct AccountLine {
    pub username: String,
    pub password: String,
    /// Human label for the base role / module role, already localised enough
    /// to read in the email.
    pub label: String,
}

/// Everything the two emails need about one prospect.
#[derive(Clone)]
pub struct DemoEmail {
    pub hospital_name: String,
    pub prospect_email: String,
    /// `fr` or `en`; anything else falls back to English.
    pub locale: String,
    pub demo_url: String,
    pub expires_at: DateTime<Utc>,
    pub accounts: Vec<AccountLine>,
    /// Whether the prospect email itself went out; reported in the team note.
    pub prospect_email_sent: bool,
}

/// Is there enough configuration to send at all?
///
/// A host with no user cannot form the `"Flux Hospitalier" <user>` sender the
/// conventions require, so that is refused rather than sent from a blank
/// `From`. The password may be absent for a relay that accepts unauthenticated
/// submission on a trusted network.
pub fn smtp_configured(config: &Config) -> bool {
    config.smtp_host.is_some() && config.smtp_user.is_some()
}

/// Build the transport for the configured relay.
fn transport(config: &Config) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
    let host = config
        .smtp_host
        .as_deref()
        .ok_or("SMTP_HOST is not configured")?;
    let port = config.smtp_port;

    // 465 → implicit TLS, 587 → STARTTLS, anything else → the operator's own
    // transport choice (plain). This mirrors the sibling website exactly.
    let mut builder = if port == 465 {
        AsyncSmtpTransport::<Tokio1Executor>::relay(host)
            .map_err(|e| format!("SMTP relay ({host}) invalid: {e}"))?
    } else if port == 587 {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)
            .map_err(|e| format!("SMTP STARTTLS relay ({host}) invalid: {e}"))?
    } else {
        let mut b = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host);
        b = b.port(port);
        // A custom port that is not a registered SMTPS/STARTTLS port is left
        // unencrypted; the operator opted out of the two safe defaults.
        let _ = &b;
        b
    };

    if let (Some(user), Some(pass)) = (&config.smtp_user, &config.smtp_pass) {
        builder = builder.credentials(Credentials::new(user.clone(), pass.clone()));
    }

    Ok(builder.build())
}

fn mailbox(name: Option<&str>, address: &str) -> Result<Mailbox, String> {
    let addr = address
        .parse()
        .map_err(|_| format!("`{address}` is not a valid email address"))?;
    Ok(Mailbox::new(name.map(|s| s.to_owned()), addr))
}

/// Send the email that carries the prospect its demo address and credentials.
pub async fn send_prospect(config: &Config, email: &DemoEmail) -> Result<(), String> {
    let user = config
        .smtp_user
        .as_deref()
        .ok_or("SMTP_USER is not configured")?;
    let from = mailbox(Some("Flux Hospitalier"), user)?;
    let to = mailbox(None, &email.prospect_email)?;
    let reply_to = mailbox(None, &email.prospect_email)?;

    let french = email.locale.trim().eq_ignore_ascii_case("fr");
    let (subject, body) = prospect_body(email, french);

    let message = Message::builder()
        .from(from)
        .to(to)
        .reply_to(reply_to)
        .subject(subject)
        .body(body)
        .map_err(|e| format!("could not build the prospect email: {e}"))?;

    transport(config)?
        .send(message)
        .await
        .map_err(|e| format!("SMTP send failed: {e}"))?;
    Ok(())
}

/// Send the internal notification that a new prospect asked for a demo.
pub async fn send_team(config: &Config, email: &DemoEmail) -> Result<(), String> {
    let user = config
        .smtp_user
        .as_deref()
        .ok_or("SMTP_USER is not configured")?;
    let from = mailbox(Some("Flux Hospitalier"), user)?;
    let to = mailbox(None, &config.to_email)?;
    // Reply-to stays the prospect: replying to the team note should reach the
    // person who asked, not bounce back to the team inbox.
    let reply_to = mailbox(None, &email.prospect_email)?;

    let french = email.locale.trim().eq_ignore_ascii_case("fr");
    let (subject, body) = team_body(email, french);

    let message = Message::builder()
        .from(from)
        .to(to)
        .reply_to(reply_to)
        .subject(subject)
        .body(body)
        .map_err(|e| format!("could not build the team email: {e}"))?;

    transport(config)?
        .send(message)
        .await
        .map_err(|e| format!("SMTP send failed: {e}"))?;
    Ok(())
}

fn account_lines(email: &DemoEmail) -> String {
    let mut out = String::new();
    for a in &email.accounts {
        out.push_str(&format!("  - {} : {} / {}\n", a.label, a.username, a.password));
    }
    out
}

fn prospect_body(email: &DemoEmail, french: bool) -> (String, String) {
    let expires = email.expires_at.format("%d/%m/%Y %H:%M UTC").to_string();
    let accounts = account_lines(email);
    if french {
        (
            format!("Votre démonstration Flux Hospitalier — {}", email.hospital_name),
            format!(
                "Bonjour,\n\n\
                 Votre démonstration Flux Hospitalier est prête. Elle est clairement \
                 identifiée comme une DÉMONSTRATION : les données sont fictives et ne \
                 doivent jamais être utilisées pour de vrais patients.\n\n\
                 Adresse de votre démonstration :\n  {url}\n\n\
                 Comptes générés pour votre établissement (isolés, mot de passe unique) :\n\
                 {accounts}\n\
                 Votre démonstration expire le {expires}.\n\n\
                 Ces identifiants ne vous sont envoyés que par courriel ; ils ne sont \
                 jamais stockés en clair côté serveur.\n\n\
                 Pour en savoir plus :\n\
                  Dépôt GitHub : https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite\n\
                  Éditrice : https://www.ubiclouder.com/\n\
                  Label « Made in Luxembourg » : https://www.made-in-luxembourg.lu/\n\n\
                 Répondez simplement à ce courriel pour nous écrire.\n\n\
                 — L'équipe Flux Hospitalier\n",
                url = email.demo_url,
            ),
        )
    } else {
        (
            format!("Your Flux Hospitalier demo — {}", email.hospital_name),
            format!(
                "Hello,\n\n\
                 Your Flux Hospitalier demo is ready. It is clearly labelled as a \
                 DEMO: the data is fictitious and must never be used for real patients.\n\n\
                 Demo address:\n  {url}\n\n\
                 Accounts generated for your hospital (isolated, unique password):\n\
                 {accounts}\n\
                 Your demo expires on {expires}.\n\n\
                 These credentials are only sent by email; they are never stored in \
                 clear on the server.\n\n\
                 Learn more:\n\
                  GitHub repository: https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite\n\
                  Publisher: https://www.ubiclouder.com/\n\
                  \"Made in Luxembourg\" label: https://www.made-in-luxembourg.lu/\n\n\
                 Simply reply to this email to reach us.\n\n\
                 — The Flux Hospitalier team\n",
                url = email.demo_url,
            ),
        )
    }
}

fn team_body(email: &DemoEmail, french: bool) -> (String, String) {
    let expires = email.expires_at.format("%d/%m/%Y %H:%M UTC").to_string();
    let accounts = account_lines(email);
    let sent = if email.prospect_email_sent {
        "yes"
    } else {
        "NO — check the prospect row's email_error"
    };
    if french {
        (
            format!(
                "Nouveau prospect — {} ({})",
                email.hospital_name, email.prospect_email
            ),
            format!(
                "Un établissement vient de demander une démonstration Flux Hospitalier.\n\n\
                 Établissement : {name}\n\
                 Courriel : {email_addr}\n\
                 Langue : {locale}\n\
                 Démonstration : {url}\n\
                 Expire le : {expires}\n\
                 Courriel prospect envoyé : {sent}\n\n\
                 Comptes générés :\n{accounts}\n",
                name = email.hospital_name,
                email_addr = email.prospect_email,
                locale = email.locale,
                url = email.demo_url,
            ),
        )
    } else {
        (
            format!(
                "New prospect — {} ({})",
                email.hospital_name, email.prospect_email
            ),
            format!(
                "A hospital just requested a Flux Hospitalier demo.\n\n\
                 Hospital: {name}\n\
                 Email: {email_addr}\n\
                 Locale: {locale}\n\
                 Demo: {url}\n\
                 Expires: {expires}\n\
                 Prospect email sent: {sent}\n\n\
                 Generated accounts:\n{accounts}\n",
                name = email.hospital_name,
                email_addr = email.prospect_email,
                locale = email.locale,
                url = email.demo_url,
            ),
        )
    }
}
