// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **How to get a certificate…** (spec 123): the window the Package window opens to say, for the server's system, how to
//! get the two PEM files its installer asks for — the certificate and its private key — in three ways: Let's Encrypt for a
//! server on the internet, mkcert for computers the developer controls, and a self-signed certificate for a quick test.
//!
//! [`guide`] builds what the window shows as plain blocks, with the server's name already in every command, so each
//! system and language can be tested without painting anything.

use crate::i18n::Tr;

/// The window's outer width.
pub const W: f32 = 680.0;

/// The server's system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Linux,
    Windows,
}

impl Os {
    pub const ALL: [Os; 3] = [Os::MacOs, Os::Linux, Os::Windows];

    /// This computer's system.
    pub fn this() -> Os {
        if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Os::MacOs => "macOS",
            Os::Linux => "Linux",
            Os::Windows => "Windows",
        }
    }
}

/// One piece of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading(String),
    Text(String),
    /// Lines to copy into a terminal (PowerShell on Windows, unless the text before says Git Bash).
    Code(String),
}

/// The name as it goes into the commands: trimmed and in lowercase, as a browser sends it; a stand-in when empty.
pub fn server_name(typed: &str) -> String {
    let n = typed.trim().to_ascii_lowercase();
    if n.is_empty() {
        "app.example.com".to_owned()
    } else {
        n
    }
}

/// This computer's name, in lowercase: the window's first suggestion.
pub fn this_computer() -> String {
    std::process::Command::new("hostname")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
        .unwrap_or_default()
}

/// The subject alternative name a self-signed certificate for `name` needs: `IP:` for an address, `DNS:` for a name.
pub fn alt_name(name: &str) -> String {
    if name.parse::<std::net::IpAddr>().is_ok() {
        format!("IP:{name}")
    } else {
        format!("DNS:{name}")
    }
}

/// The `openssl` line that makes a self-signed certificate `<name>.crt` and its key `<name>.key` in the current folder.
pub fn openssl_line(name: &str) -> String {
    format!(
        "openssl req -x509 -newkey rsa:2048 -nodes -days 825 -keyout {name}.key -out {name}.crt -subj \"/CN={name}\" -addext \"subjectAltName={}\"",
        alt_name(name)
    )
}

/// What the window shows for `os` and the server `typed`, in the language of `tr`.
pub fn guide(tr: &Tr, os: Os, typed: &str) -> Vec<Block> {
    let name = server_name(typed);
    let n = name.as_str();
    let give = |cert: &str, key: &str| Block::Text(tr.cert_give.replace("{cert}", cert).replace("{key}", key));
    let mut b = vec![Block::Text(tr.cert_intro.to_owned())];
    if os == Os::MacOs {
        b.push(Block::Text(tr.cert_mac_folders.to_owned()));
    }

    // 1. Let's Encrypt.
    b.push(Block::Heading(tr.cert_public.to_owned()));
    b.push(Block::Text(tr.cert_public_why.to_owned()));
    let live = format!("/etc/letsencrypt/live/{n}");
    match os {
        Os::MacOs => {
            b.push(Block::Code(format!("brew install certbot\nbrew services stop nginx\nsudo certbot certonly --standalone -d {n}\nbrew services start nginx")));
            b.push(give(&format!("{live}/fullchain.pem"), &format!("{live}/privkey.pem")));
            b.push(Block::Text(tr.cert_renew.to_owned()));
            b.push(Block::Code("brew services stop nginx\nsudo certbot renew\nbrew services start nginx".to_owned()));
        }
        Os::Linux => {
            b.push(Block::Code(format!("sudo apt install certbot\nsudo systemctl stop nginx\nsudo certbot certonly --standalone -d {n}\nsudo systemctl start nginx")));
            b.push(give(&format!("{live}/fullchain.pem"), &format!("{live}/privkey.pem")));
            b.push(Block::Text(tr.cert_renew.to_owned()));
            b.push(Block::Code("sudo systemctl stop nginx\nsudo certbot renew\nsudo systemctl start nginx".to_owned()));
        }
        Os::Windows => {
            b.push(Block::Text(tr.cert_public_win.replace("{name}", n)));
            b.push(give(&format!("C:\\certs\\{n}-chain.pem"), &format!("C:\\certs\\{n}-key.pem")));
        }
    }

    // 2. mkcert.
    b.push(Block::Heading(tr.cert_local.to_owned()));
    b.push(Block::Text(tr.cert_local_why.to_owned()));
    let make = format!("mkcert -cert-file {n}.pem -key-file {n}-key.pem {n}");
    match os {
        Os::MacOs => b.push(Block::Code(format!("brew install mkcert nss\nmkcert -install\nmkdir -p ~/certs && cd ~/certs\n{make}"))),
        Os::Linux => b.push(Block::Code(format!("sudo apt install mkcert libnss3-tools\nmkcert -install\nmkdir -p ~/certs && cd ~/certs\n{make}"))),
        Os::Windows => b.push(Block::Code(format!("winget install FiloSottile.mkcert\nmkcert -install\nmkdir C:\\certs; cd C:\\certs\n{make}"))),
    }
    match os {
        Os::Windows => b.push(give(&format!("C:\\certs\\{n}.pem"), &format!("C:\\certs\\{n}-key.pem"))),
        _ => b.push(give(&format!("~/certs/{n}.pem"), &format!("~/certs/{n}-key.pem"))),
    }

    // 3. Self-signed.
    b.push(Block::Heading(tr.cert_self.to_owned()));
    b.push(Block::Text(tr.cert_self_why.to_owned()));
    match os {
        Os::Windows => {
            b.push(Block::Text(tr.cert_win_openssl.to_owned()));
            // Git Bash turns an argument that starts with `/` into a Windows path; `/CN=…` must reach openssl as it is.
            b.push(Block::Code(format!("mkdir -p /c/certs && cd /c/certs\nMSYS_NO_PATHCONV=1 {}", openssl_line(n))));
            b.push(give(&format!("C:\\certs\\{n}.crt"), &format!("C:\\certs\\{n}.key")));
        }
        _ => {
            b.push(Block::Code(format!("mkdir -p ~/certs && cd ~/certs\n{}", openssl_line(n))));
            b.push(give(&format!("~/certs/{n}.crt"), &format!("~/certs/{n}.key")));
        }
    }
    b
}

/// The window.
pub struct CertHelp {
    pub name: String,
    pub os: Os,
}

impl Default for CertHelp {
    fn default() -> Self {
        CertHelp { name: this_computer(), os: Os::this() }
    }
}

impl CertHelp {
    /// Draw the window; `false` once it was closed.
    pub fn show(&mut self, ctx: &egui::Context, tr: &Tr) -> bool {
        let mut open = true;
        let mut close = false;
        crate::panels::fixed_dialog::show(ctx, tr.cert_title.to_owned(), W, &mut open, |ui| {
            let width = ui.available_width();
            ui.horizontal(|ui| {
                ui.label(tr.cert_name);
                ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(240.0).hint_text("app.example.com"));
            });
            ui.horizontal(|ui| {
                ui.label(tr.cert_system);
                for os in Os::ALL {
                    ui.selectable_value(&mut self.os, os, os.name());
                }
            });
            ui.separator();
            let blocks = guide(tr, self.os, &self.name);
            egui::ScrollArea::vertical().id_salt("cert-help").max_height(ctx.content_rect().height() * 0.6).show(ui, |ui| {
                ui.set_width(width);
                for (i, block) in blocks.iter().enumerate() {
                    match block {
                        Block::Heading(t) => {
                            ui.add_space(8.0);
                            ui.add(egui::Label::new(egui::RichText::new(t).strong()).wrap());
                        }
                        Block::Text(t) => {
                            ui.add(egui::Label::new(t).wrap());
                        }
                        Block::Code(code) => {
                            ui.add_space(2.0);
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.set_width(width - 16.0);
                                ui.horizontal_top(|ui| {
                                    let mut shown = code.as_str();
                                    ui.add(egui::TextEdit::multiline(&mut shown).code_editor().desired_rows(code.lines().count()).desired_width(width - 96.0).id_salt(("cert-code", i)));
                                    if ui.button(tr.cert_copy).clicked() {
                                        ui.ctx().copy_text(code.clone());
                                    }
                                });
                            });
                            ui.add_space(2.0);
                        }
                    }
                }
            });
            ui.separator();
            if ui.button(tr.inst_close).clicked() {
                close = true;
            }
        });
        open && !close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    fn text(blocks: &[Block]) -> String {
        blocks
            .iter()
            .map(|b| match b {
                Block::Heading(t) | Block::Text(t) | Block::Code(t) => t.as_str(),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Spec 123: every system in every language says the three ways, with the name typed — in lowercase — in every command
    /// and file, and no `{slot}` left.
    #[test]
    fn every_system_in_every_language_names_the_server_in_the_three_ways() {
        for lang in Language::ALL {
            let tr = lang.tr();
            for s in [tr.pkg_cert_help, tr.cert_title, tr.cert_intro, tr.cert_name, tr.cert_system, tr.cert_public, tr.cert_public_why, tr.cert_public_win, tr.cert_local, tr.cert_local_why, tr.cert_self, tr.cert_self_why, tr.cert_renew, tr.cert_win_openssl, tr.cert_give, tr.cert_mac_folders, tr.cert_copy] {
                assert!(!s.trim().is_empty(), "{}: an empty sentence", lang.code());
            }
            assert!(tr.cert_give.contains("{cert}") && tr.cert_give.contains("{key}") && tr.cert_public_win.contains("{name}"), "{}: the slots", lang.code());
            for os in Os::ALL {
                let blocks = guide(&tr, os, "  MacBook-Pro.local ");
                let all = text(&blocks);
                assert!(!all.contains('{') && !all.contains("MacBook-Pro"), "{} {}: {all}", lang.code(), os.name());
                assert_eq!(blocks.iter().filter(|b| matches!(b, Block::Heading(_))).count(), 3, "{} {}", lang.code(), os.name());
                assert!(all.contains("mkcert -cert-file macbook-pro.local.pem -key-file macbook-pro.local-key.pem macbook-pro.local"), "{}", os.name());
                assert!(all.contains("subjectAltName=DNS:macbook-pro.local"), "{}", os.name());
                assert_eq!(all.contains(tr.cert_mac_folders), os == Os::MacOs, "the macOS folders, on macOS only");
                match os {
                    Os::Windows => {
                        assert!(all.contains("MSYS_NO_PATHCONV=1 openssl") && all.contains("C:\\certs\\macbook-pro.local-chain.pem") && all.contains("winget install FiloSottile.mkcert"));
                        assert!(!all.contains("sudo"), "no sudo on Windows");
                    }
                    _ => assert!(all.contains("sudo certbot certonly --standalone -d macbook-pro.local") && all.contains("/etc/letsencrypt/live/macbook-pro.local/fullchain.pem") && all.contains("sudo certbot renew")),
                }
            }
        }
        assert_eq!(server_name("   "), "app.example.com", "an empty name gives the stand-in");
        println!("cert help: 3 systems × 6 languages, 3 ways each, the name in lowercase in every command and file");
    }

    #[test]
    fn an_ip_address_gets_an_ip_alternative_name() {
        assert_eq!(alt_name("10.0.0.7"), "IP:10.0.0.7");
        assert_eq!(alt_name("::1"), "IP:::1");
        assert_eq!(alt_name("app.example.com"), "DNS:app.example.com");
        assert!(openssl_line("192.168.1.20").contains("-subj \"/CN=192.168.1.20\" -addext \"subjectAltName=IP:192.168.1.20\""));
    }

    /// The self-signed line, run with this computer's `openssl` (on macOS its own LibreSSL), makes a certificate and a key
    /// whose alternative name is the one typed — the check a browser makes.
    #[cfg(unix)]
    #[test]
    fn the_self_signed_line_makes_a_certificate_for_the_name() {
        let dir = std::env::temp_dir().join(format!("prc-cert-help-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let openssl = if std::path::Path::new("/usr/bin/openssl").exists() { "/usr/bin/openssl" } else { "openssl" };
        for name in ["macbook-pro.local", "10.0.0.7"] {
            let line = openssl_line(name).replacen("openssl", openssl, 1);
            let out = std::process::Command::new("sh").arg("-c").arg(&line).current_dir(&dir).output().unwrap();
            assert!(out.status.success(), "{line}: {}", String::from_utf8_lossy(&out.stderr));
            assert!(std::fs::read_to_string(dir.join(format!("{name}.key"))).unwrap().contains("PRIVATE KEY"), "a PEM key");
            let shown = std::process::Command::new(openssl).args(["x509", "-noout", "-text", "-in"]).arg(dir.join(format!("{name}.crt"))).output().unwrap();
            let shown = String::from_utf8_lossy(&shown.stdout);
            let want = if name.starts_with("10.") { format!("IP Address:{name}") } else { format!("DNS:{name}") };
            assert!(shown.contains(&want), "{name}: {shown}");
            println!("{openssl}: {name}.crt names {want}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
