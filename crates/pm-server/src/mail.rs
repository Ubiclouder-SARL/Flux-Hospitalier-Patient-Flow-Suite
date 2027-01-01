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
//! registry never stores them. A failed send leaves the prospect row with
//! `email_error` set; the admin resend action rotates the tenant passwords and
//! emails a fresh set (see [`crate::api::funnel`]).
//!
//! Bodies and account labels follow the prospect locale: French, English,
//! German, Spanish, Italian, Dutch and Polish; anything else falls back to
//! English.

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
    /// Human label for the base role / module role, localised to the
    /// prospect's language.
    pub label: String,
}

/// Everything the two emails need about one prospect.
#[derive(Clone)]
pub struct DemoEmail {
    pub hospital_name: String,
    pub prospect_email: String,
    /// One of `fr`, `en`, `de`, `es`, `it`, `nl`, `pl`; anything else falls
    /// back to English.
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

    let lang = locale_key(&email.locale);
    let (subject, body) = prospect_body(email, lang);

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

    let lang = locale_key(&email.locale);
    let (subject, body) = team_body(email, lang);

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

fn locale_key(locale: &str) -> &'static str {
    match locale.trim().to_lowercase().as_str() {
        "fr" => "fr",
        "en" => "en",
        "de" => "de",
        "es" => "es",
        "it" => "it",
        "nl" => "nl",
        "pl" => "pl",
        _ => "en",
    }
}

fn prospect_body(email: &DemoEmail, lang: &str) -> (String, String) {
    let expires = email.expires_at.format("%d/%m/%Y %H:%M UTC").to_string();
    let accounts = account_lines(email);
    match lang {
        "fr" => (
            format!(r#"Votre démonstration Flux Hospitalier — {hospital_name}"#, hospital_name = email.hospital_name),
            format!(
                r#"Bonjour,

Votre démonstration Flux Hospitalier est prête. Elle est clairement identifiée comme une DÉMONSTRATION : les données sont fictives et ne doivent jamais être utilisées pour de vrais patients.

Adresse de votre démonstration :
  {url}

Comptes générés pour votre établissement (isolés, mot de passe unique) :
{accounts}

Votre démonstration expire le {expires}.

Ces identifiants ne vous sont envoyés que par courriel ; ils ne sont jamais stockés en clair côté serveur.

Pour en savoir plus :
  Dépôt GitHub : https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite
  Éditrice : https://www.ubiclouder.com/
  Label « Made in Luxembourg » : https://www.made-in-luxembourg.lu/

Répondez simplement à ce courriel pour nous écrire.

— L'équipe Flux Hospitalier
"#,
                url = email.demo_url,
                accounts = accounts,
                expires = expires,
            ),
        ),
        "en" => (
            format!(r#"Your Flux Hospitalier demo — {hospital_name}"#, hospital_name = email.hospital_name),
            format!(
                r#"Hello,

Your Flux Hospitalier demo is ready. It is clearly labelled as a DEMO: the data is fictitious and must never be used for real patients.

Demo address:
  {url}

Accounts generated for your hospital (isolated, unique password):
{accounts}

Your demo expires on {expires}.

These credentials are only sent by email; they are never stored in clear on the server.

Learn more:
  GitHub repository: https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite
  Publisher: https://www.ubiclouder.com/
  "Made in Luxembourg" label: https://www.made-in-luxembourg.lu/

Simply reply to this email to reach us.

— The Flux Hospitalier team
"#,
                url = email.demo_url,
                accounts = accounts,
                expires = expires,
            ),
        ),
        "de" => (
            format!(r#"Ihre Flux Hospitalier Demo — {hospital_name}"#, hospital_name = email.hospital_name),
            format!(
                r#"Hallo,

Ihre Flux Hospitalier Demo ist bereit. Sie ist ausdrücklich als DEMONSTRATION gekennzeichnet: Die Daten sind fiktiv und dürfen niemals für echte Patienten verwendet werden.

Adresse Ihrer Demonstration:
  {url}

Für Ihr Krankenhaus generierte Zugänge (isoliert, eindeutiges Passwort):
{accounts}

Ihre Demonstration läuft ab am {expires}.

Diese Zugangsdaten werden nur per E-Mail versendet; sie werden auf dem Server niemals im Klartext gespeichert.

Weitere Informationen:
  GitHub-Repository: https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite
  Herausgeberin: https://www.ubiclouder.com/
  Gütesiegel „Made in Luxembourg“: https://www.made-in-luxembourg.lu/

Antworten Sie einfach auf diese E-Mail, um uns zu erreichen.

— Das Flux Hospitalier Team
"#,
                url = email.demo_url,
                accounts = accounts,
                expires = expires,
            ),
        ),
        "es" => (
            format!(r#"Su demostración Flux Hospitalier — {hospital_name}"#, hospital_name = email.hospital_name),
            format!(
                r#"Hola,

Su demostración Flux Hospitalier está lista. Está claramente identificada como una DEMOSTRACIÓN: los datos son ficticios y nunca deben usarse para pacientes reales.

Dirección de su demostración:
  {url}

Cuentas generadas para su hospital (aisladas, contraseña única):
{accounts}

Su demostración expira el {expires}.

Estas credenciales solo se envían por correo electrónico; nunca se almacenan en claro en el servidor.

Para más información:
  Repositorio GitHub: https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite
  Editora: https://www.ubiclouder.com/
  Etiqueta «Made in Luxembourg»: https://www.made-in-luxembourg.lu/

Simplemente responda a este correo para contactarnos.

— El equipo de Flux Hospitalier
"#,
                url = email.demo_url,
                accounts = accounts,
                expires = expires,
            ),
        ),
        "it" => (
            format!(r#"La sua demo Flux Hospitalier — {hospital_name}"#, hospital_name = email.hospital_name),
            format!(
                r#"Salve,

La sua demo Flux Hospitalier è pronta. È chiaramente identificata come una DEMO: i dati sono fittizi e non devono mai essere usati per pazienti reali.

Indirizzo della sua demo:
  {url}

Account generati per il suo ospedale (isolati, password unica):
{accounts}

La sua demo scade il {expires}.

Queste credenziali vengono inviate solo via email; non sono mai memorizzate in chiaro sul server.

Per saperne di più:
  Repository GitHub: https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite
  Editrice: https://www.ubiclouder.com/
  Etichetta «Made in Luxembourg»: https://www.made-in-luxembourg.lu/

Rispondete semplicemente a questa email per contattarci.

— Il team Flux Hospitalier
"#,
                url = email.demo_url,
                accounts = accounts,
                expires = expires,
            ),
        ),
        "nl" => (
            format!(r#"Uw Flux Hospitalier-demo — {hospital_name}"#, hospital_name = email.hospital_name),
            format!(
                r#"Hallo,

Uw Flux Hospitalier-demo is klaar. Deze is duidelijk gemarkeerd als een DEMO: de gegevens zijn fictief en mogen nooit worden gebruikt voor echte patiënten.

Adres van uw demo:
  {url}

Accounts gegenereerd voor uw ziekenhuis (geïsoleerd, uniek wachtwoord):
{accounts}

Uw demo vervalt op {expires}.

Deze inloggegevens worden alleen per e-mail verstuurd; ze worden nooit in cleartext op de server opgeslagen.

Meer informatie:
  GitHub-repository: https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite
  Uitgever: https://www.ubiclouder.com/
  Keurmerk „Made in Luxembourg“: https://www.made-in-luxembourg.lu/

Antwoord eenvoudig op deze e-mail om ons te bereiken.

— Het Flux Hospitalier-team
"#,
                url = email.demo_url,
                accounts = accounts,
                expires = expires,
            ),
        ),
        "pl" => (
            format!(r#"Twoja demonstracja Flux Hospitalier — {hospital_name}"#, hospital_name = email.hospital_name),
            format!(
                r#"Dzień dobry,

Twoja demonstracja Flux Hospitalier jest gotowa. Jest wyraźnie oznaczona jako DEMONSTRACJA: dane są fikcyjne i nigdy nie powinny być używane dla rzeczywistych pacjentów.

Adres twojej demonstracji:
  {url}

Wygenerowane konta dla twojego szpitala (izolowane, unikalne hasło):
{accounts}

Twoja demonstracja wygasa {expires}.

Te dane logowania są wysyłane wyłącznie e-mailem; nigdy nie są przechowywane jawnie na serwerze.

Więcej informacji:
  Repozytorium GitHub: https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite
  Wydawczyni: https://www.ubiclouder.com/
  Etykieta „Made in Luxembourg”: https://www.made-in-luxembourg.lu/

Wystarczy odpowiedzieć na tego e-maila, aby się z nami skontaktować.

— Zespół Flux Hospitalier
"#,
                url = email.demo_url,
                accounts = accounts,
                expires = expires,
            ),
        ),
        _ => unreachable!("locale_key only yields known languages"),
    }
}

fn team_body(email: &DemoEmail, lang: &str) -> (String, String) {
    let expires = email.expires_at.format("%d/%m/%Y %H:%M UTC").to_string();
    let accounts = account_lines(email);
    let sent = match lang {
        "fr" => {
            if email.prospect_email_sent {
                r#"oui"#
            } else {
                r#"NON — voir email_error dans la fiche prospect"#
            }
        }
        "en" => {
            if email.prospect_email_sent {
                r#"yes"#
            } else {
                r#"NO — check the prospect row's email_error"#
            }
        }
        "de" => {
            if email.prospect_email_sent {
                r#"ja"#
            } else {
                r#"NEIN — siehe email_error im Prospect-Eintrag"#
            }
        }
        "es" => {
            if email.prospect_email_sent {
                r#"sí"#
            } else {
                r#"NO — consulte email_error en la ficha del prospecto"#
            }
        }
        "it" => {
            if email.prospect_email_sent {
                r#"sì"#
            } else {
                r#"NO — controlla email_error nella scheda del prospecto"#
            }
        }
        "nl" => {
            if email.prospect_email_sent {
                r#"ja"#
            } else {
                r#"NEE — zie email_error in de prospectregistratie"#
            }
        }
        "pl" => {
            if email.prospect_email_sent {
                r#"tak"#
            } else {
                r#"NIE — sprawdź email_error w rekordzie potencjalnego klienta"#
            }
        }
        _ => "yes",
    };
    match lang {
        "fr" => (
            format!(
                r#"Nouveau prospect — {hospital_name} ({prospect_email})"#,
                hospital_name = email.hospital_name,
                prospect_email = email.prospect_email,
            ),
            format!(
                r#"Un établissement vient de demander une démonstration Flux Hospitalier.

Établissement : {name}
Courriel : {email_addr}
Langue : {locale}
Démonstration : {url}
Expire le : {expires}
Courriel prospect envoyé : {sent}

Comptes générés :
{accounts}
"#,
                name = email.hospital_name,
                email_addr = email.prospect_email,
                locale = email.locale,
                url = email.demo_url,
                expires = expires,
                sent = sent,
                accounts = accounts,
            ),
        ),
        "en" => (
            format!(
                r#"New prospect — {hospital_name} ({prospect_email})"#,
                hospital_name = email.hospital_name,
                prospect_email = email.prospect_email,
            ),
            format!(
                r#"A hospital just requested a Flux Hospitalier demo.

Hospital : {name}
Email : {email_addr}
Locale : {locale}
Demo : {url}
Expires : {expires}
Prospect email sent : {sent}

Generated accounts:
{accounts}
"#,
                name = email.hospital_name,
                email_addr = email.prospect_email,
                locale = email.locale,
                url = email.demo_url,
                expires = expires,
                sent = sent,
                accounts = accounts,
            ),
        ),
        "de" => (
            format!(
                r#"Neuer Interessent — {hospital_name} ({prospect_email})"#,
                hospital_name = email.hospital_name,
                prospect_email = email.prospect_email,
            ),
            format!(
                r#"Ein Krankenhaus hat eben eine Flux Hospitalier Demo angefordert.

Krankenhaus : {name}
E-Mail : {email_addr}
Sprache : {locale}
Demo : {url}
Läuft ab : {expires}
Prospect-E-Mail gesendet : {sent}

Generierte Zugänge:
{accounts}
"#,
                name = email.hospital_name,
                email_addr = email.prospect_email,
                locale = email.locale,
                url = email.demo_url,
                expires = expires,
                sent = sent,
                accounts = accounts,
            ),
        ),
        "es" => (
            format!(
                r#"Nuevo prospecto — {hospital_name} ({prospect_email})"#,
                hospital_name = email.hospital_name,
                prospect_email = email.prospect_email,
            ),
            format!(
                r#"Un hospital acaba de solicitar una demostración de Flux Hospitalier.

Hospital : {name}
Correo electrónico : {email_addr}
Idioma : {locale}
Demo : {url}
Expira : {expires}
Correo del prospecto enviado : {sent}

Cuentas generadas:
{accounts}
"#,
                name = email.hospital_name,
                email_addr = email.prospect_email,
                locale = email.locale,
                url = email.demo_url,
                expires = expires,
                sent = sent,
                accounts = accounts,
            ),
        ),
        "it" => (
            format!(
                r#"Nuovo prospecto — {hospital_name} ({prospect_email})"#,
                hospital_name = email.hospital_name,
                prospect_email = email.prospect_email,
            ),
            format!(
                r#"Un ospedale ha appena richiesto una demo di Flux Hospitalier.

Ospedale : {name}
Email : {email_addr}
Lingua : {locale}
Demo : {url}
Scade : {expires}
Email del prospecto inviata : {sent}

Account generati:
{accounts}
"#,
                name = email.hospital_name,
                email_addr = email.prospect_email,
                locale = email.locale,
                url = email.demo_url,
                expires = expires,
                sent = sent,
                accounts = accounts,
            ),
        ),
        "nl" => (
            format!(
                r#"Nieuwe prospect — {hospital_name} ({prospect_email})"#,
                hospital_name = email.hospital_name,
                prospect_email = email.prospect_email,
            ),
            format!(
                r#"Een ziekenhuis heeft zojuist een Flux Hospitalier-demo aangevraagd.

Ziekenhuis : {name}
E-mail : {email_addr}
Taal : {locale}
Demo : {url}
Vervalt : {expires}
E-mail van prospect verstuurd : {sent}

Gegenereerde accounts:
{accounts}
"#,
                name = email.hospital_name,
                email_addr = email.prospect_email,
                locale = email.locale,
                url = email.demo_url,
                expires = expires,
                sent = sent,
                accounts = accounts,
            ),
        ),
        "pl" => (
            format!(
                r#"Nowy potencjalny klient — {hospital_name} ({prospect_email})"#,
                hospital_name = email.hospital_name,
                prospect_email = email.prospect_email,
            ),
            format!(
                r#"Szpital właśnie poprosił o demonstrację Flux Hospitalier.

Szpital : {name}
E-mail : {email_addr}
Język : {locale}
Demonstracja : {url}
Wygasa : {expires}
E-mail do potencjalnego klienta wysłany : {sent}

Wygenerowane konta:
{accounts}
"#,
                name = email.hospital_name,
                email_addr = email.prospect_email,
                locale = email.locale,
                url = email.demo_url,
                expires = expires,
                sent = sent,
                accounts = accounts,
            ),
        ),
        _ => unreachable!("locale_key only yields known languages"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn sample(locale: &str, sent: bool) -> DemoEmail {
        DemoEmail {
            hospital_name: "Centre Hospitalier Saint-Léon".into(),
            prospect_email: "direction@hopital.lu".into(),
            locale: locale.into(),
            demo_url: "https://demo.example/t/saint-leon/".into(),
            expires_at: Utc
                .with_ymd_and_hms(2027, 1, 15, 9, 30, 0)
                .single()
                .unwrap(),
            accounts: vec![AccountLine {
                username: "saint-leon-admin".into(),
                password: "MotDePasseUnique-2027".into(),
                label: "Administration".into(),
            }],
            prospect_email_sent: sent,
        }
    }

    const LOCALES: [&str; 7] = ["fr", "en", "de", "es", "it", "nl", "pl"];

    #[test]
    fn locale_key_maps_all_supported_locales_and_falls_back_to_english() {
        for lang in LOCALES {
            assert_eq!(locale_key(lang), lang);
            assert_eq!(locale_key(&format!(" {} ", lang.to_uppercase())), lang);
        }
        for unknown in ["", "xx", "pt", "zh", "fr-FR"] {
            assert_eq!(locale_key(unknown), "en", "unknown locale {unknown}");
        }
    }

    #[test]
    fn prospect_body_is_localised_for_every_locale() {
        let markers = [
            ("fr", "DÉMONSTRATION"),
            ("en", "DEMO"),
            ("de", "DEMONSTRATION"),
            ("es", "DEMOSTRACIÓN"),
            ("it", "DEMO"),
            ("nl", "DEMO"),
            ("pl", "DEMONSTRACJA"),
        ];
        for (lang, marker) in markers {
            let email = sample(lang, false);
            let (subject, body) = prospect_body(&email, lang);
            assert!(
                subject.contains("Centre Hospitalier Saint-Léon"),
                "{lang} subject: {subject}"
            );
            // The hospital name is carried by the subject line; the body names
            // the demo, credentials, expiry and reassurance links.
            for needle in [
                "https://demo.example/t/saint-leon/",
                "saint-leon-admin",
                "MotDePasseUnique-2027",
                "Administration",
                "15/01/2027 09:30 UTC",
                "https://github.com/Ubiclouder-SARL/Flux-Hospitalier-Patient-Flow-Suite",
                "https://www.ubiclouder.com/",
                "https://www.made-in-luxembourg.lu/",
                marker,
            ] {
                assert!(
                    body.contains(needle),
                    "{lang} body missing `{needle}`:\n{body}"
                );
            }
        }
    }

    #[test]
    fn team_body_is_localised_and_reports_prospect_delivery() {
        let sent_markers = [
            ("fr", "oui", "NON"),
            ("en", "yes", "NO"),
            ("de", "ja", "NEIN"),
            ("es", "sí", "NO"),
            ("it", "sì", "NO"),
            ("nl", "ja", "NEE"),
            ("pl", "tak", "NIE"),
        ];
        for (lang, sent_yes, sent_no) in sent_markers {
            let delivered = sample(lang, true);
            let (subject, body) = team_body(&delivered, lang);
            assert!(
                subject.contains("Centre Hospitalier Saint-Léon")
                    && subject.contains("direction@hopital.lu"),
                "{lang} subject: {subject}"
            );
            for needle in [
                "Centre Hospitalier Saint-Léon",
                "direction@hopital.lu",
                "https://demo.example/t/saint-leon/",
                "saint-leon-admin",
                "MotDePasseUnique-2027",
                "15/01/2027 09:30 UTC",
                sent_yes,
            ] {
                assert!(
                    body.contains(needle),
                    "{lang} team body missing `{needle}`:\n{body}"
                );
            }
            assert!(
                !body.contains(sent_no),
                "{lang} delivered team body unexpectedly says not sent:\n{body}"
            );

            let failed = sample(lang, false);
            let (_, failed_body) = team_body(&failed, lang);
            assert!(
                failed_body.contains(sent_no),
                "{lang} failed team body missing `{sent_no}`:\n{failed_body}"
            );
        }
    }

    #[test]
    fn account_lines_carry_label_username_and_password() {
        let email = sample("fr", false);
        let lines = account_lines(&email);
        assert!(lines.contains("  - Administration : saint-leon-admin / MotDePasseUnique-2027"));
    }
}
