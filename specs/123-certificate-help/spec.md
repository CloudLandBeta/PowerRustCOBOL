# Spec 123 — How to get a certificate, from the Package window

**Status:** implemented (2.1.97)

## Why

The operator: *"Coloque um botão na tela de empacotamento para explicar com instruções claras e simples como gerar PEM,
certificados etc para cada SO suportado."*

The installer of a package with a Backend asks for a certificate and its private key in PEM format (spec 119). Nothing in
the IDE said how to get them. Installing cnd-prc-project on this Mac showed what goes wrong without help: a certificate
made for `localhost` was given for `macbook-pro.local`, and the files sat in Downloads and Documents, which macOS does not
let the installer read.

## What

1. The Package window (spec 122) has a button **How to get a certificate…** under its questions and under its result.
2. It opens a window, **Certificates for HTTPS**, that asks the server's name (suggested: this computer's name, in
   lowercase) and the server's system (macOS, Linux, Windows; suggested: this computer's), and shows three ways, each with
   why to choose it, the commands to copy (with the name already in them) and the two files to give the installer:
   1. **Let's Encrypt** — a server people reach on the internet by a domain name: `certbot` on macOS and Linux, win-acme on
      Windows.
   2. **mkcert** — computers you control (tests, an office network).
   3. **A self-signed certificate** — `openssl`, for a quick test; on Windows in Git Bash.
3. An IP address gets an `IP:` subject alternative name, a name a `DNS:` one.
4. On macOS it says to keep the files out of Downloads, Desktop and Documents.
5. Every sentence is in the IDE's six languages; the commands are the same in all of them.

## Not in scope

- Making the certificate from the IDE. The window explains; the developer runs the commands.
- The Install on This Computer window (it may link to the same window later).
