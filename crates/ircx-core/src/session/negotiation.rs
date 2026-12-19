//! Capability negotiation and SASL, up to the end of registration.

use super::*;

impl SessionState {
    pub(super) fn handle_pong(&mut self, message: &Message) {
        let token = message
            .params
            .last()
            .map(String::as_str)
            .unwrap_or_default();
        let Some((expected, sent)) = self.ping.take() else {
            return;
        };
        if expected != token {
            self.ping = Some((expected, sent));
            return;
        }
        let lag_ms = sent.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
        self.lag_ms = Some(lag_ms);
        self.emit(IrcxEvent::LagChanged {
            network: self.config.network.clone(),
            lag_ms,
        });
    }

    pub(super) fn handle_cap(&mut self, message: &Message) {
        let subcommand = message.param(1).unwrap_or_default().to_ascii_uppercase();
        let list = message
            .params
            .last()
            .map(String::as_str)
            .unwrap_or_default();

        match subcommand.as_str() {
            "LS" => {
                let more = message.param(2) == Some("*");
                self.caps.record_available(list);
                if !more {
                    if self.handle_sts() {
                        return;
                    }
                    let lines = self.caps.request_lines();
                    if lines.is_empty() {
                        self.finish_negotiation();
                    }
                    for line in lines {
                        self.send_line(line);
                    }
                }
            }
            "ACK" => {
                let had_read_marker = self.caps.is_enabled("draft/read-marker");
                self.caps.ack(list);
                if self.registered && !had_read_marker && self.caps.is_enabled("draft/read-marker")
                {
                    self.request_query_markers();
                }
                self.emit_caps();
                if !self.caps.negotiating() {
                    self.finish_negotiation();
                }
            }
            "NAK" => {
                self.caps.nak();
                self.notice(
                    Severity::Info,
                    format!("{} turned down: {list}", self.network_name()),
                    &message.raw,
                );
                if !self.caps.negotiating() {
                    self.finish_negotiation();
                }
            }
            "NEW" => {
                let includes_sts = list.split_whitespace().any(|entry| {
                    entry
                        .split_once('=')
                        .map_or(entry, |(name, _)| name)
                        .eq_ignore_ascii_case("sts")
                });
                self.caps.record_available(list);
                if includes_sts && self.handle_sts() {
                    return;
                }
                for line in self.caps.request_lines() {
                    self.send_line(line);
                }
            }
            "DEL" => {
                let removable = list
                    .split_whitespace()
                    .filter(|cap| !cap.eq_ignore_ascii_case("sts"))
                    .collect::<Vec<_>>()
                    .join(" ");
                if !self.caps.remove(&removable).is_empty() {
                    self.emit_caps();
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_sts(&mut self) -> bool {
        let Some(advertisement) = self.caps.value("sts").and_then(sts::parse) else {
            return false;
        };

        if !self.sts_verified_transport {
            if self.config.tls {
                return false;
            }
            if let Some(port) = advertisement.port {
                self.actions.push(Action::StsUpgrade { port });
                return true;
            }
            return false;
        }

        if let Some(duration) = advertisement.duration {
            self.actions.push(Action::StsPolicy {
                host: self.config.host.clone(),
                port: self.sts_upgrade_port,
                duration,
            });
        }
        false
    }

    /// Registration cannot finish until SASL has, so `CAP END` waits for the
    /// exchange rather than racing it.
    pub(super) fn finish_negotiation(&mut self) {
        if self.cap_ended {
            return;
        }
        match self.start_sasl() {
            true => {}
            false => self.end_negotiation(),
        }
    }

    pub(super) fn end_negotiation(&mut self) {
        if !self.cap_ended {
            self.cap_ended = true;
            self.send_line("CAP END".into());
        }
    }

    /// `true` when an exchange is now in flight.
    pub(super) fn start_sasl(&mut self) -> bool {
        let Some(credentials) = self.config.sasl.clone() else {
            return false;
        };
        if !self.caps.is_enabled("sasl") {
            self.fail_sasl(format!(
                "{} does not offer SASL, so ircx connected without authenticating",
                self.network_name()
            ));
            return false;
        }
        if !sasl::offers(self.caps.value("sasl"), credentials.mechanism) {
            self.fail_sasl(format!(
                "{} does not accept SASL {}",
                self.network_name(),
                sasl::mechanism_token(credentials.mechanism)
            ));
            return false;
        }
        // EXTERNAL authenticates with the credentials of the layer underneath,
        // which for IRC is the TLS client certificate. Refused where there is
        // none to present rather than sent anyway: the 904 that comes back
        // otherwise is answered with a sentence about a password, and EXTERNAL
        // has no password in it. #373, #401.
        if credentials.mechanism == SaslMechanism::External
            && self.config.client_certificate.is_none()
        {
            self.fail_sasl(
                "SASL EXTERNAL authenticates with a client certificate, and this network has \
                 none set. Choose a certificate file in this network's settings, or another \
                 mechanism."
                    .to_owned(),
            );
            return false;
        }

        self.set_sasl(SaslStatus::InProgress);
        self.send_command(
            "AUTHENTICATE",
            &[sasl::mechanism_token(credentials.mechanism)],
        );
        true
    }

    pub(super) fn handle_authenticate(&mut self, message: &Message) {
        let Some(credentials) = self.config.sasl.clone() else {
            return;
        };
        let Some(param) = message.param(0) else {
            return;
        };

        // PLAIN and EXTERNAL answer the empty challenge and are done. SCRAM is
        // four messages, so everything after the first is data it has to read.
        let hash = match credentials.mechanism {
            SaslMechanism::ScramSha256 => Some(scram::Hash::Sha256),
            SaslMechanism::ScramSha512 => Some(scram::Hash::Sha512),
            _ => None,
        };

        let Some(hash) = hash else {
            if param != "+" {
                return;
            }
            let payload = match credentials.mechanism {
                SaslMechanism::Plain => sasl::plain_payload(
                    &credentials.account,
                    credentials.password.as_deref().unwrap_or_default(),
                ),
                _ => String::new(),
            };
            return self.send_payload(&payload);
        };

        if param == "+" && self.scram.is_none() {
            let (exchange, first) = scram::Scram::start(
                hash,
                &credentials.account,
                credentials.password.as_deref().unwrap_or_default(),
                &scram::nonce(&ring::rand::SystemRandom::new()),
            );
            self.scram = Some(exchange);
            return self.send_payload(&STANDARD.encode(first));
        }

        // A challenge longer than one line arrives in 400-byte pieces, and a
        // short piece is what ends it — the same rule the outgoing side keeps.
        // Nothing a real server sends here is that long, but a challenge read
        // half-way is a signature that fails for the wrong reason.
        if param != "+" {
            self.challenge.push_str(param);
            if param.len() == sasl::CHUNK {
                return;
            }
        }
        let challenge = std::mem::take(&mut self.challenge);
        let Ok(decoded) = STANDARD.decode(&challenge) else {
            return self.abort_scram(&scram::ScramError::Malformed("not base64"));
        };
        let Ok(decoded) = String::from_utf8(decoded) else {
            return self.abort_scram(&scram::ScramError::Malformed("not text"));
        };

        let Some(exchange) = self.scram.as_mut() else {
            return;
        };
        if exchange.expecting_signature() {
            match exchange.verify(&decoded) {
                // The server proved it knew the password too. The empty
                // response is what tells it we are done, and 903 follows.
                Ok(()) => self.send_payload(""),
                Err(why) => self.abort_scram(&why),
            }
            return;
        }
        match exchange.respond(&decoded) {
            Ok(reply) => self.send_payload(&STANDARD.encode(reply)),
            Err(why) => self.abort_scram(&why),
        }
    }

    pub(super) fn send_payload(&mut self, payload: &str) {
        for chunk in sasl::chunks(payload) {
            self.send_command("AUTHENTICATE", &[&chunk]);
        }
    }

    /// A SCRAM exchange that cannot be finished stops the connection, as a
    /// rejected password does: carrying on would leave the user unauthenticated
    /// while the client acted as though they were signed in.
    ///
    /// `AUTHENTICATE *` first, which is how a client abandons an exchange —
    /// without it the server is left waiting on a response that is never coming.
    ///
    /// Which sentence the user gets turns on whose fault it was. Four of the
    /// five ways an exchange dies are the server answering wrongly, and ircx is
    /// the side that walked away — so saying the server "rejected the account"
    /// and to go and check the password is wrong twice over. Walked against a
    /// proxy that forged the server's signature: the window said something was
    /// answering for the account, and then sent the reader to the password
    /// field.
    pub(super) fn abort_scram(&mut self, why: &scram::ScramError) {
        self.scram = None;
        self.challenge.clear();
        self.send_command("AUTHENTICATE", &["*"]);
        let said = why.to_string();
        let message = match why.is_the_credentials() {
            true => self.sasl_refused(&said),
            false => self.sasl_untrusted(&said),
        };
        self.abort_sasl(message);
    }

    /// What a rejected login says to the person who has to fix it.
    ///
    /// The server's own words go in the middle rather than at the end, because
    /// Libera answers `904` with "SASL authentication failed" and a sentence
    /// built around it read "SASL authentication with Libera.Chat failed —
    /// SASL authentication failed". Naming the account matters: it is as
    /// likely to be wrong as the password, and it is not on screen anywhere.
    pub(super) fn sasl_refused(&self, reason: &str) -> String {
        let who = match self.sasl_account() {
            Some(account) => format!(" the account {account}"),
            None => String::new(),
        };
        let said = match reason.trim().is_empty() {
            true => String::new(),
            false => format!(" — {reason}"),
        };
        // EXTERNAL has no password to be wrong, and the thing that is wrong is
        // not in this network's settings at all: the certificate is fine, the
        // account simply does not claim it. #401 — and the same complaint #373
        // made about the sentence sent before one was ever sent.
        let fix = match self.config.sasl.as_ref().map(|sasl| sasl.mechanism) {
            Some(SaslMechanism::External) => {
                "Register this certificate's fingerprint with the account — on the network, \
                 not here."
            }
            _ => "Check the account name and password in this network's settings.",
        };
        format!("{} rejected{who}{said}. {fix}", self.network_name())
    }

    /// What an exchange the *server* could not hold up its end of says.
    ///
    /// Nobody rejected anything here: ircx stopped, because a server that
    /// cannot prove it knows the password is not one to sign in to. The reason
    /// already says what went wrong, so this adds only where to look — and says
    /// plainly that the password is not it, because the sentence it replaces
    /// sent people there.
    pub(super) fn sasl_untrusted(&self, reason: &str) -> String {
        let who = match self.sasl_account() {
            Some(account) => format!(" as {account}"),
            None => String::new(),
        };
        format!(
            "ircx stopped signing in to {}{who}: {reason}. The password is not what is wrong \
             here — check the address and port this network points at.",
            self.network_name()
        )
    }

    pub(super) fn sasl_account(&self) -> Option<&str> {
        self.config
            .sasl
            .as_ref()
            .map(|sasl| sasl.account.as_str())
            .filter(|account| !account.is_empty())
    }

    /// A failure the user can fix by editing the network, so it stops the
    /// connection instead of quietly leaving them unauthenticated.
    pub(super) fn abort_sasl(&mut self, message: String) {
        self.set_sasl(SaslStatus::Failed {
            message: message.clone(),
        });
        self.note(SERVER_TARGET, MessageKind::Client, message.clone());
        self.set_status(ConnectionStatus::Failed { message });
        self.actions.push(Action::Close);
    }

    /// A capability the server never offered is not an authentication failure:
    /// say so loudly and carry on as a plain connection.
    pub(super) fn fail_sasl(&mut self, message: String) {
        self.set_sasl(SaslStatus::Failed {
            message: message.clone(),
        });
        self.notice(Severity::Warning, message.clone(), "");
        self.note(SERVER_TARGET, MessageKind::Client, message);
    }
}
