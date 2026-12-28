<!--
SPDX-License-Identifier: Apache-2.0
Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL AI contributors

Licensed under the Apache License, Version 2.0.
See the LICENSE file in the project root for full license information.
-->

<p align="center">
  <img src="assets/images/powerrustcobol-mascot.png" alt="PowerRustCOBOL AI — a chibi samurai robot mascot" width="360">
</p>

<p align="center">
  <em>A modern, Rust-powered RAD (Rapid Application Development) environment for COBOL —<br>
  design forms visually, run them on a fast tree-walking runtime, and ship them as a native binary,<br>
  a WebAssembly web application, or a mobile app.</em>
</p>

<p align="center">
  <a href="#license"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue.svg"></a>
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-orange.svg">
  <img alt="Status: active development" src="https://img.shields.io/badge/status-active%20development-success.svg">
</p>

---

> ### 📊 New in version 2.1: Visual Insights, dashboards of your COBOL data
>
> Turn indexed files, SQL tables, spreadsheets, web services and the rows of your own COBOL
> programs into **interactive dashboards and printed reports**. You draw them in **Visual
> Insight Studio**, publish them as numbered versions, and show them on a desktop form, in a
> web page or in a mobile app. The data stays in your COBOL Backend. Ten dashboards and six
> reports come as examples. [See the gallery ↓](#visual-insights)

> ### ⚡ New in version 2.1: a Desktop Build with no Rust toolchain
>
> **Build** now makes your Desktop application the way a Web application is made: your COBOL
> is compiled to a **WebAssembly module**, packed into a copy of a prebuilt native **runner**,
> and written as one executable in `bin/`. On the measuring machine the five example projects
> built in 0.4 to 0.8 seconds with **no Rust toolchain installed**, and every frame they draw
> was identical, pixel for pixel, to the one the Cargo-built program draws. A project that
> needs something the runner does not run yet (an `EXEC RUST` block, an External Crate, a call
> to a Backend, Data Binding) still takes the Cargo path, and Build says which line sent it
> there. [How it works ↓](#version-21-the-desktop-build-on-webassembly)

> ### 🌐 New in version 2: Web and Mobile applications
>
> The COBOL you already write, the Form Designer you already use — and now **File ▸ New
> Project** also offers **Web** and **Mobile**. A Web application is built to
> **WebAssembly** and runs in the browser; a Mobile application is the same bundle in an
> Android package (and an iOS app for the simulator). The part that must stay secret — files,
> databases, keys — lives in a COBOL **Backend** that the page reaches with
> `CALL … WITH WEBSOCKET LINKAGE`. [How it works ↓](#version-2-web-and-mobile-applications)

> ### 🤖 New: build whole COBOL applications with Claude Code
>
> PowerRustCOBOL AI now plugs into **[Claude Code](https://www.anthropic.com/claude-code)**,
> Anthropic's coding agent. Describe an application, paste a sketch of the screen you
> want, or hand it a written specification — Claude Code designs the forms, writes the
> COBOL, defines the indexed files, compiles, **looks at every screen and clicks through
> it** before it calls the work done. One menu item connects the two:
> **Settings ▸ Configure Claude Code**. [How it works ↓](#build-applications-with-claude-code)

## Version 2: Web and Mobile applications

Version 2 adds two **project kinds** beside the Desktop project every earlier version made.
The kind is chosen once, in **File ▸ New Project** (Desktop, Web, Android phone and
tablet, iOS iPhone and iPad), and a project written before kinds existed is a Desktop
project that loads unchanged. You keep one language, one Form Designer and one control
catalogue; what changes is what **Build** makes:

| Kind | Forms live in | Form file | Build makes |
| ---- | ------------- | --------- | ----------- |
| **Desktop** | `forms/` | `.cfrm` | a native executable in `bin/` |
| **Web** | `webforms/` | `.wcfrm` | a static **WebAssembly** bundle in `dist/web/` — host it anywhere that serves files |
| **Mobile** | `mobileforms/` | `.mcfrm` | the same bundle, then an **Android package** (`dist/mobile/android/<Name>-debug.apk`) or an **iOS app for the simulator** (`dist/mobile/ios/<Name>-debug.app`) |

A Web or Mobile project may also have a **Backend** (`backend/`): COBOL that runs on the
native runtime and holds everything a page must not — files, SQL, keys. It is part of the
project, not a kind of its own.

### How it works

```mermaid
flowchart LR
    subgraph PAGE["The page (browser, or the mobile shell)"]
        PL["Player<br/>prebuilt, draws any form<br/>HTML + CSS3"]
        PM["Program module<br/>your COBOL, compiled to<br/>WebAssembly — no interpreter"]
        PL <--> PM
    end
    PM -- "CALL … WITH WEBSOCKET LINKAGE<br/>JSON over TLS, bearer token" --> BE["Backend<br/>native runtime: files, SQL, HTTP, secrets"]
    BE -- "sign-in, sign-up, reset" --> IDP["Identity provider<br/>Cognito · Keycloak · Entra"]
```

- **The compiler generates WebAssembly directly.** The program module is your COBOL
  compiled to one self-contained `.wasm` — no interpreter and no COBOL runtime in the
  browser. Beside it goes the **player**, a prebuilt form engine the IDE ships and copies
  into every bundle, so **a Web build needs no Rust toolchain**. The module is held equal
  to the interpreter by the conformance runs: the NIST CCVS85 NC, IF and IC modules all
  run to zero failures on the generated code (measured at 2.0.36).
- **The same Form Designer.** Forms, controls, layers, the Properties panel, themes and
  responsive layout carry over. Each control is classed by where it can run; the ones that
  need a server (a database, an indexed file) go through the Backend, and the SqlDatabase
  control is Backend-only, so it is not in the Web and Mobile toolbox. The **Canvas 2D**,
  **Canvas 3D** and graphics objects (ImageBuffer, Plot, Scene3D, Physics2D, Physics3D)
  are available on every platform.
- **A Backend in COBOL.** The page calls the programs the Backend **exports**, by name:

  ```cobol
  CALL "GET-CUSTOMER" WITH WEBSOCKET LINKAGE
      USING BY REFERENCE CUSTOMER-REC
      RETURNING RESULT-REC
      ON EXCEPTION
          COBOL::"WS-LAST-ERROR" ( WS-CLASS WS-CODE WS-MESSAGE )
          SET LBL-STATUS::Caption TO WS-MESSAGE
  END-CALL
  ```

  The arguments are COBOL groups, sent as JSON. The connection, the bearer token (JWT), the
  framing, the reconnection and the token refresh are the runtime's, and the channel is
  encrypted on top of TLS. The Backend side is `backend/exports.toml` plus ordinary COBOL
  in `backend/src/`; programs reach the database with `COBOL::SqlDatabase::…` (no
  `EXEC SQL` needed) or with `EXEC SQL`. A versioned contract tells an old page whether
  a new Backend still understands it.
- **Backend tools in `rcrun`:** `rcrun backend run` serves it for development,
  `describe` writes its interface description, `check` compares the contract with the
  released ones, `release` records it, `build` makes the headless binary
  `bin/<name>-backend`, and `auth test` checks the identity-provider settings.
- **Sign-in and links.** The **Authentication** control talks to an identity provider
  (Cognito, Keycloak, Entra) through the Backend — sign-in, sign-up, confirmation and
  password reset — and the **Hyperlink** control is a real link on the page: `http`,
  `https`, `mailto`, `tel`, `sms`, an address on the same page, or a download.
- **CSS3 for the look.** An application stylesheet and one per form style the page, and
  the stylesheet wins over a property. A Single-Page Application is the default,
  standalone form pages the alternative.
- **Preview in a web view.** The designer's **Preview** builds the bundle, serves it on a
  loopback port and shows it in the system web view; its controls window picks a device
  (phone, tablet or desktop sizes), the orientation, the pixel ratio, the colour scheme
  and the page language, and a change to a form, a stylesheet or the Backend reaches the
  open page.
- **Mobile.** The bundle runs inside the PowerRustCOBOL mobile shell (Tauri 2). **Run** with
  a phone or an Android emulator connected builds, installs and starts the application and
  shows its log in the Output panel; a release package is signed with your own key. The
  phone's secure store (`COBOL::SecureStore`, `SecureLoad`, `SecureDelete`) and deep links
  are available as device features.
- **Security by default.** The Build scans your project's own files for secrets and stops
  on one, gives the bundle a Content-Security-Policy and the cross-origin-isolation
  headers, writes `/.well-known/security.txt` from a `[security]` table, and — for
  Mobile — can pin the certificates of the application's web view. A release Backend refuses a literal secret
  in its configuration: write `env:NAME` or `file:PATH`.
- **The coding agent knows the kinds.** The Claude Code plugin below and the IDE's
  assistant, Grace, know project kinds, the Backend, `CALL … WITH WEBSOCKET LINKAGE` and
  `COBOL::SqlDatabase`; `create_project` takes the kind.

### Try it

Open **File ▸ Open Project** and choose one of the examples — each Web or Mobile project
runs from its **Preview** or **Run** button:

| Example | What it shows |
| ------- | ------------- |
| `examples/PowerWebHello` | the smallest Web project: a form with a side menu and a Backend |
| `examples/PowerMobileHello` | the smallest Mobile project |
| `examples/PowerOficina` | a workshop-management application — queue, quotes, approvals, payments, reports — with a Backend over indexed files |
| `examples/PowerAnalyticsWeb` | the look of the desktop PowerAnalytics dashboard on the web |

To make your own, choose the kind in **File ▸ New Project**. Outside the IDE, a Web or
Mobile project builds through the coding-agent tool server (`rcrun mcp`, its `build`
tool) — the same Build the IDE's button runs — while `rcrun build` makes native
binaries.

### What each target needs

| You build | You need |
| --------- | -------- |
| a Web application | nothing beyond the IDE — no Rust toolchain; the player is prebuilt |
| a Desktop application | nothing beyond the IDE on the WebAssembly path (the default since version 2.1); Rust and the platform linker when the project takes the Cargo path |
| a Backend release binary | Rust and the platform linker (a Backend release binary is built by Cargo) |
| an Android package | the Android SDK and NDK, Java 17 to 21, the Rust target of the phone and the Tauri command line — the Build names each one that is missing |
| an iOS app for the simulator | a Mac with Xcode 16 or later |

### Honest scope

Version 2 is under active development, and this README says what is measured, not what is
hoped:

- A web form's COBOL is a subset: files, SQL and other server-side work belong in the
  Backend, and the Build refuses what cannot run in a page, naming the line.
- **iOS:** the application for the simulator is built; a release archive for a device or
  the store is **not built yet**, and an iOS project has no Xcode project.
- Browser coverage has been measured in Chromium and in the system web views (WebKit,
  including the iOS simulator's); Safari on a Mac and the Android web view on a physical
  device are not measured yet.
- Some acceptance criteria of the WebAssembly specs are still open, and
  [`specs/WASM-OPEN-ACS.md`](specs/WASM-OPEN-ACS.md) lists each one with the test meant to
  prove it. The series itself is indexed in [`specs/WASM-INDEX.md`](specs/WASM-INDEX.md).

The full reference is the Developer's Guide chapters
[Web and Mobile applications](docs/developers-guide-en.md#23-web-and-mobile-applications),
[The Backend and the secure channel](docs/developers-guide-en.md#24-the-backend-and-the-secure-channel),
[Mobile applications: Android and iOS](docs/developers-guide-en.md#25-mobile-applications-android-and-ios)
and [Graphics: Canvas 2D, Canvas 3D and the graphics objects](docs/developers-guide-en.md#26-graphics-canvas-2d-canvas-3d-and-the-graphics-objects).

## Version 2.1: the Desktop Build on WebAssembly

Until version 2.1, **Build** turned a Desktop project into a Rust project and compiled it with
Cargo: every machine that built an application needed Rust 1.95.0 and the platform linker, and
the first build took a long time. From version 2.1 the default is the **WebAssembly path**:

```mermaid
flowchart LR
    SRC["Your COBOL + forms"] --> GEN["Generator<br/>COBOL → WebAssembly module"]
    GEN --> PACK["Module + machine code<br/>packed into a copy of prc-runner"]
    PACK --> EXE["bin/yourapp"]
    SRC -. "EXEC RUST, External Crates,<br/>or what the runner does not run yet" .-> CARGO["Cargo path<br/>needs Rust"]
    CARGO --> EXE
```

- **No Rust toolchain on the build machine.** The runner, `prc-runner`, is installed beside
  the IDE and `rcrun`; Build packs your module into a copy of it. The end user still installs
  nothing.
- **The same program.** The WebAssembly path is held to the interpreter that runs your program
  under **Run** and **Run Form**: the same output, byte for byte, the same exit code, and the
  same pixels on every form.
- **A Build says which path it took, and why.** The IDE's Output (`Path: WebAssembly (no Rust
  toolchain used)` or `Path: Cargo, because …`) and `rcrun build` (`Path   : …`) both print it.
- **Two settings** (Project Settings ▸ Desktop application): *Build path* (WebAssembly or
  Cargo) and *Include the machine code*. `rcrun build --cargo` and `rcrun build
  --no-machine-code` do the same for one Build.
- **Still on the Cargo path:** `EXEC RUST`, External Crates, the **Debug** button, and what
  the runner does not run yet — a call to a Backend (`CALL … WITH WEBSOCKET LINKAGE`, the
  `WS-…` verbs, `AUTH-OP`), Data Binding, the sign-in control, the phone's secure store, a
  control whose design names a program data item, a report printed into a Viewer, and a few
  language extensions (user-defined functions, the list methods of collections, formatting,
  control collections). Build names the construct and its line; the full list, with what to
  do about each, is in
  [the Developer's Guide, chapter 18](docs/developers-guide-en.md#18-building-a-distributable-binary).

| Measured on macOS arm64 (Apple M3 Pro) | Result |
| -------------------------------------- | ------ |
| Build of the five example projects, the slowest of five Builds each | 0.4 to 0.8 s, no Rust toolchain on the machine |
| The same forms drawn by the WebAssembly-built and the Cargo-built program | 6 projects, 426 pairs of pictures at three window sizes, **0 differing pixels** |
| NIST CCVS85 through the generator and the runner, the eight finished modules | 380 of 380 programs run, 8 363 assertions passed, 0 failed |
| The ten-times project (90 forms, 66 550 lines) | 68.2 s, over the 30-second goal; reported, not hidden |

**Honest scope.**

- These figures were measured on **macOS** only. The same measurements on Windows and Linux,
  the check that a program built on one system runs under the runner of another, and the
  installers are **not run yet**: they are four continuous-integration workflows that can only
  start from the `main` branch, and seven of the twenty acceptance criteria of the
  specification stay open until they have run
  ([`specs/WASM-PROGRESS.md`](specs/WASM-PROGRESS.md) names each one).
- The largest test project does not meet the 30-second goal (68.2 s); the five example
  projects take under a second.
- The English documents are the reference for version 2.1. The documents in Portuguese,
  Spanish, French, Japanese and Chinese are brought up to date in release 2.1.100.

## Visual Insights

A **Visual Insight** is an interactive dashboard of your application's data: pages of KPI
cards, charts, maps and tables that answer one another. Click a bar, a slice or a month, and
every other visual on the page follows it.

[![The dashboard "Sales around the world": six KPI cards, a map of the world shaded by revenue, a donut of the continents, bars by product, lines by month, stacked columns by channel, a table of countries and a text with the findings](assets/images/insights/sales-around-the-world.jpg)](assets/images/insights/sales-around-the-world.jpg)

You make one in **Visual Insight Studio**, which the IDE opens in the browser, in three steps:

```mermaid
flowchart LR
    DS["1 Sources<br/>files, tables, services,<br/>COBOL programs"] --> Q["2 Queries<br/>join, filter,<br/>calculate, enrich"]
    Q --> D["3 Design<br/>visuals, filters,<br/>themes"]
    D -->|Publish| V["Numbered version"]
    V --> F["Desktop form"]
    V --> W["Web page"]
    V --> M["Mobile app"]
    V --> P["PDF and paper"]
```

- **Your data, wherever it is.** Indexed (ISAM) files, SQL tables (SQLite, PostgreSQL,
  MySQL), CSV, JSON, Excel and Parquet files, REST services, files on Amazon S3, and any
  COBOL program that hands over rows.
- **Fifteen visuals.** KPI card, gauge, column, bar, line, area, donut, table, treemap,
  scatter, heatmap, 3D columns you turn with the mouse, word cloud, maps of the world, of a
  continent or of one country by its states, and *Insights*, a text about the data that
  rewrites itself when the data changes.
- **Filters and parameters.** Readers narrow a page by a list, a range or a period.
  Another application can open an insight on the values it chooses, through its address.
- **A look of its own.** Eight themes in one click, then gradients, transparency, shadow,
  glow, movement and moving backgrounds, or a theme you write in CSS. Text keeps its contrast
  with what is behind it, and nothing moves for a reader who asked the system for less motion.
- **Reports for paper.** A page can also be a report in bands, with groups, subtotals, page
  numbers, barcodes and QR codes. It prints from the browser, from a form, from COBOL or from
  the command line, one PDF for each customer if you like.
- **For the reader:** *Explain* says in sentences what a visual shows. The page's data saves
  as CSV, JSON, XML or SQL. You can also let readers write notes, and ask for a visual in
  words, which needs a language model you configure.
- **The data stays in the Backend.** The page holds no SQL and no password: it asks a COBOL
  Backend, which applies the rules on who sees which rows and columns.
- **A published version never changes.** Each has a number and a hash of every file. You can
  compare two versions, go back to one, and promote one to Test and Production.
- **Your COBOL is in charge.** On a form, a **Viewer** shows the insight. The program turns
  its pages, sets its filters and hears what the reader selected.

### Gallery of dashboards

These ten are in the project `examples/InsightGallery`, two or three pages each. Click a
picture to see the whole page. Every name and number in them is invented.

| Emergency department | Patient encounters |
| :---: | :---: |
| [![Emergency department: KPI cards over a map of patients by state, visits by month, a donut of urgency, and a heatmap of days and hours](assets/images/insights/emergency-department-small.jpg)](assets/images/insights/emergency-department.jpg) | [![Patient encounters: KPI cards over encounters by month, a treemap of what departments bill, who pays, a map by state, and a heatmap of ages by department](assets/images/insights/patient-encounters-small.jpg)](assets/images/insights/patient-encounters.jpg) |
| **Healthcare** · Who comes in, when, and how long they wait | **Healthcare** · Care by department, what it costs and who pays |

| Actual vs. budget | Cash and receivables |
| :---: | :---: |
| [![Actual vs. budget: KPI cards against the budget, revenue by month with the budget as a dashed line, companies against their budget, and spending by account](assets/images/insights/actual-vs-budget-small.jpg)](assets/images/insights/actual-vs-budget.jpg) | [![Cash and receivables: money in against money out by month, a donut of what drains the cash, and a heatmap of the tightest weeks](assets/images/insights/cash-and-receivables-small.jpg)](assets/images/insights/cash-and-receivables.jpg) |
| **Financial** · Revenue and spending against the plan | **Financial** · Money in and out, who owes and how late |

| Workforce and attrition | Inventory control |
| :---: | :---: |
| [![Workforce and attrition: a map of where people live, the size of each department, office or home, how people feel, and a heatmap of experience](assets/images/insights/workforce-and-attrition-small.jpg)](assets/images/insights/workforce-and-attrition.jpg) | [![Inventory control: 3D columns of categories by warehouse, stock against sales by month, a treemap of products, and a heatmap of where shelves run empty](assets/images/insights/inventory-control-small.jpg)](assets/images/insights/inventory-control.jpg) |
| **Management** · People, how they feel, who leaves and when | **Management** · Stock by warehouse and what to order again |

| Company overview | Sales around the world |
| :---: | :---: |
| [![Company overview: revenue, profit and customers, growth by division, seasons against the target, a donut of regions, and a summary for the board](assets/images/insights/company-overview-small.jpg)](assets/images/insights/company-overview.jpg) | [![Sales around the world, second page: maps of the United States, Brazil and Europe shaded by revenue, and bars of the states and regions that sell the most](assets/images/insights/sales-in-four-countries-small.jpg)](assets/images/insights/sales-in-four-countries.jpg) |
| **Executive** · Results against the target, for the board | **Executive** · Its second page: the United States, Brazil, Spain and France |

| Business summary | Contact center |
| :---: | :---: |
| [![Business summary: a map of sales by state, sales by month and customer size, bars by industry, a treemap of products, and a gauge against the target](assets/images/insights/business-summary-small.jpg)](assets/images/insights/business-summary.jpg) | [![Contact center: a word cloud of what people ask about, channels through the day, a map of callers by state, and a heatmap of days and hours](assets/images/insights/contact-center-small.jpg)](assets/images/insights/contact-center.jpg) |
| **Assorted** · Sales and profit by industry, product and customer | **Assorted** · What people ask, when, and how well they are answered |

### Gallery of printed reports

These six are in the project `examples/PrintReports`, whose form shows each one in a Viewer.

| Consulting invoice | Coffee export invoice |
| :---: | :---: |
| ![A consulting invoice: a night harbor on its cover, then its phases with subtotals and a donut of what it bills](assets/images/insights/consulting-invoice-small.jpg) | ![A coffee export invoice: a drawing of coffee hills on its cover, then its lots, freight and insurance, a bar chart and a QR code](assets/images/insights/coffee-export-invoice-small.jpg) |
| **With a cover** · Letter | **With a cover** · A4 |

| Store sales summary | Weekly attendance log |
| :---: | :---: |
| ![A store sales summary: totals, two charts and thirty stores by region with subtotals, on two sheets](assets/images/insights/store-sales-summary-small.jpg) | ![A weekly attendance log: a row for each person and a column for each day, by team](assets/images/insights/weekly-attendance-log-small.jpg) |
| **Facts and figures only** · A4 | **Facts and figures only** · Letter, landscape |

| Grocery receipt | Payment receipt |
| :---: | :---: |
| ![Three grocery receipts on an 80 mm roll, each with its total and a barcode](assets/images/insights/grocery-receipt-small.jpg) | ![A payment receipt with a stub, the sum in words, a QR code and a place to sign](assets/images/insights/payment-receipt-small.jpg) |
| **Receipt** · 80 mm roll | **Receipt** · 210 × 148 mm, with a stub |

### See them live

In the IDE, choose **Help ▸ Examples ▸ Insights** and one of the sixteen. It opens in Visual
Insight Studio, where you can click through it, change it, or point its queries at your own
tables. The dashboards came in version 2.1.315 and the printed reports in 2.1.319, so an
older download does not have them. [Build from the source](#getting-started) or install a later
release.

**Honest scope.**

- On a **desktop form**, the interactive page runs on macOS and Windows, in the application's
  main window; on Windows it has not been checked by hand yet. On Linux, and on a form opened
  as a window of its own, a summary of the page shows instead.
- On a **web or mobile form**, the reader must sign in, because the Backend only gives an
  insight's data to a user it knows.

How to make, publish, secure and deploy one is in
[the Developer's Guide, chapter 27](docs/developers-guide-en.md#27-visual-insights).

## Build applications with Claude Code

On its own, a coding agent does not know RustCOBOL: it cannot see the compiler, it
guesses at controls and properties, and it does not know that generated COBOL is never
edited by hand. PowerRustCOBOL AI gives it what it is missing, so it works the way an
experienced PowerRustCOBOL developer would — only much faster.

### How the integration works

```mermaid
flowchart LR
    CC["Claude Code<br/>(your installation)"] -- "PowerRustCOBOL plugin:<br/>skills, reviewer" --> P[(plugin)]
    CC -- "HTTP 127.0.0.1, access token" --> IDE["PowerRustCOBOL AI<br/>tool server"]
    CC -- "stdio, when the IDE is closed" --> R["rcrun mcp"]
    IDE --> PRJ["the project open<br/>in the IDE"]
    R --> PRJ2["the project in<br/>Claude Code's folder"]
```

**Settings ▸ Configure Claude Code** installs the **PowerRustCOBOL plugin** into the Claude Code
already on your machine, once, for every project. It uses Claude Code's own
`claude plugin` commands, writes nothing into your project folders, and refuses to install
if the bundle would carry an API key or a personal path. The plugin brings:

- **Two tool servers (MCP).** `powerrustcobol-ide` is served by the running IDE on
  `127.0.0.1` (port 5720 by default) and admits only requests carrying the IDE's access
  token; it works on the project open in the IDE, which reloads what the agent changes.
  When the IDE is closed, Claude Code starts `rcrun mcp` instead and works on the project
  in its own folder.
- **Seventeen tools** that act through the product itself, never around it:
  `create_project` and `open_project`; `add_to_project`; `add_crate` and `remove_crate`,
  which register and unregister a third-party Rust crate for `EXEC RUST` blocks as the IDE's
  Project's Crates dialog does, so a session that cannot reach the IDE can still do it;
  `regenerate` (the IDE's own
  generator); `check` (the IDE's own Check, which names the form, the control ▸ event
  and the handler line of each error); `describe` and `set_definition`, which read and
  write the **Definition for AI** the developer gives each form, control, layer, indexed
  file and field, so the agent learns what an element is *for* before it changes it;
  `validate`; `build` (a native binary for a Desktop project, the WebAssembly bundle for
  a Web or Mobile one); `list_files`; `kb_lookup`
  and `kb_search` over the same Knowledge Base the IDE's assistant uses; `render_form`,
  which gives the agent **a picture of a form** as Run Form draws it — at any window size,
  or inside the application shell; `run_form`, which **runs a form off screen through a
  script** (type, click, wait, read a property back) and returns what the program
  displayed, any runtime error and a picture of where the form ended up; and
  `add_powerchat`, which adds a complete AI chat to the application on request.
- **The live reference** of the version you run — the Developer's Guide, the supported
  COBOL-85 syntax, every control with its properties, methods and events, every built-in,
  the `.cfrm` and `.cidx` formats — plus a **patterns pack** of working forms (application
  shell, ContentPane screen, indexed-file maintenance, DataGrid, REST call, AI question,
  modal dialog). A name that is not in the reference does not exist for the agent.
- **Thirteen skills** — create a form, add a control and bind its event, define an indexed
  file, add assets, write a Common Code procedure, check and fix, report a gap, build an
  application, the application shell and navigation, layout and themes, SQL with embedded
  `EXEC SQL`, and — for version 2 — building a Web or Mobile application and writing its
  Backend — plus a **reviewer** the agent runs before it calls a change done.
- **Golden rules** every generated application follows: responsive at any resolution,
  the Spatial theme, a side menu with screens embedded in its content pane, a slick and
  lean layout, built-in controls first, every text in six languages switched at run time,
  GitHub if you want it, PowerChat only when you ask, idiomatic RustCOBOL — the language's
  extensions used in place of scratch fields (see *Code style* in the Developer's Guide) — and a
  comment above every `CALL` to a procedure saying what it will do, which data items it uses and
  what they hold when it returns.

When you ask for something the product cannot do yet, the agent does not invent it: it
builds the part that works and writes a **gap report** in `docs/compiler-requests/`,
shown in the project tree under **Compiler requests**.

### Getting started

1. Install Claude Code (see Anthropic's
   [Claude Code documentation](https://docs.anthropic.com/en/docs/claude-code)) and sign in.
2. Start PowerRustCOBOL AI. The first time, it offers to **Connect a coding agent**;
   otherwise use **Settings ▸ Configure Claude Code**. **Settings ▸ Coding Agent Settings** shows
   the plugin version, the tool server's address, the port and the access token, and
   updates the plugin after an IDE upgrade.
3. Start a new Claude Code session in your project's folder (or in an empty folder for
   a new application).
4. The first time the agent uses each PowerRustCOBOL tool, Claude Code asks you to allow
   it — answer *Yes, and don't ask again*.

### Three ways to work

**From a few sentences.** Describe the application and let the agent ask what it needs:

```text
Create a Marketing Campaign Management application: campaigns, audiences and results
kept in indexed files, a dashboard with a chart of results per campaign, and a screen
to maintain each table.
```

The agent agrees the screens and the data with you, then builds in a fixed order — the
indexed files first, then the main form with its side menu, then one screen at a time.
After each screen it regenerates, checks until the compiler is clean, looks at the
screen with `render_form` and drives it with `run_form` before going on.

**From a sketch or a picture of the interface.** Paste a hand-drawn sketch, a mock-up or
a screenshot of an existing system into the Claude Code prompt and ask for that screen.
The agent builds the form with real controls and a responsive layout, renders it, and
compares the picture with what you gave it — at a laptop size and a wide-monitor size
when you ask.

**With Spec-Driven Development.** For anything larger, have the agent write the
specification before any code, and review each step yourself:

1. **Specify** — `docs/specs/<feature>/spec.md`: what the operator needs, in plain words,
   with acceptance criteria you can check. No implementation yet.
2. **Plan** — `plan.md`: the forms, indexed files, Common Code and controls the
   specification needs, checked against the product's reference, with the gaps named.
3. **Tasks** — `tasks.md`: small, ordered steps, each one verifiable with `check`,
   `render_form` or `run_form`.
4. **Implement** — the agent works through the tasks one at a time, ticking each off
   only when its check passes, and the reviewer runs before it reports.

Because every step is written down, you can stop and resume between sessions, hand a
task to a teammate, and see exactly why the application is shaped the way it is.

The agent can also write the documentation of what it built, keep the project in a
private GitHub repository, and — when a screen needs more than COBOL — write Rust
directly into a form's `EXEC RUST` block.

The full reference is the Developer's Guide chapter
[Working with a coding agent (Claude Code)](docs/developers-guide-en.md#working-with-a-coding-agent-claude-code).

## Overview

<!-- 📷 welcome.png — ## Overview […] **PowerRustCOBOL AI** brings COBOL into -->
<p align="center"><img src="assets/images/screenshots/welcome.png" alt="The PowerRustCOBOL AI welcome screen: product name, version and Apache-2.0 licence over the full-window background image, with the menu bar and toolbar above" width="900"></p>

**PowerRustCOBOL AI** brings COBOL into a modern desktop development experience. It pairs a
practical subset of the **COBOL-85 standard** with a visual form designer, a rich widget
toolbox, an interactive debugger, and a compiler that turns a project into one
**self-contained native binary** — no COBOL source shipped inside it — or, since
version 2, into a **WebAssembly web application** or a **mobile app**.

<!-- 📷 theide.png — **self-contained native binary** — no COBOL source shipped inside it. […] | Name | Role | -->
<p align="center"><img src="assets/images/screenshots/theide.png" alt="The IDE with a project open: the project tree listing Forms, Indexed Files, Common Code, Generated Code, Project's Crates, Assets and Knowledge Base; the Project Settings form in the main pane; the Output panel along the bottom" width="900"></p>


| Name                  | Role                                                                                                                                                                                                            |
| --------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **RustCOBOL**         | The language and compiler (a COBOL dialect with visual RAD extensions).                                                                                                                                         |
| **PowerRustCOBOL AI** | The RAD IDE — the desktop application you design and build with. Window titles, the welcome screen and the About dialog all show the product under this name; folder names on disk keep the original spelling. |
| **rcrun**             | The command-line runtime/build tool.                                                                                                                                                                            |

> ⚠️ COBOL data-item names, paragraph names, and all generated COBOL source always remain
> in **English**, regardless of the IDE's selected interface language.

## Goals

- **Make COBOL approachable** with a visual, drag-and-drop form designer and live preview.
- **Run COBOL fast** on a clean tree-walking interpreter — no external runtime required.
- **Create modern applications** with Agentic AI capabilities, themed forms, GPU support, solid COBOL-85 support (NIST tested)
- **Ship real apps**: compile a project into a single native executable that embeds its
  forms and program logic.
- **Reach the web and the phone** (version 2): build the same forms and COBOL to a
  WebAssembly bundle that runs in the browser, or to an Android package or an iOS app,
  with the data and the secrets in a COBOL Backend.
- **Stay self-contained**: the default toolchain needs no system COBOL, no FFmpeg, and no
  proprietary dependencies.
- **Be honest about scope**: implement the parts of COBOL-85 that matter for building
  applications today, and clearly mark what is partial or out of scope.

## What's implemented

<!-- 📷 therad.png — ## What's implemented […] PowerRustCOBOL AI is an IDE -->
<p align="center"><img src="assets/images/screenshots/therad.png" alt="The Form Designer editing a Maps demo form: the Forms list and control toolbox on the left, the design canvas with an OpenStreetMap view in the centre, and the properties pane on the right showing Geometry, Form Properties and COBOL Structure" width="900"></p>

PowerRustCOBOL AI is an IDE and a working visual RAD environment for COBOL, not a prototype: a
form designer with over **40 widgets** and pixel-parity rendering from canvas to
compiled binary, a COBOL-85 language core with **exact fixed-point arithmetic**,
**INDEXED (ISAM)** files with real transactions, SQL / REST / chart integrations,
an **agentic AI assistant mesh**, and a compiler that emits a **single native
binary** with no `.cbl` source inside it — and, from version 2, **Web and Mobile
projects** built to WebAssembly (with a COBOL Backend, sign-in, CSS3 styling and a
web-view Preview), with the same COBOL-85 core underneath. **[Visual Insights](#visual-insights)**
add dashboards and printed reports of your application's data.

> **Every capability has its own row in the
> [PowerRustCOBOL AI Support Matrix](docs/cobol-support-matrix-en.md)** — including
> whether it comes from **COBOL-85**, a **later ISO standard (2002–2023/26)**, or
> is a **PowerRustCOBOL AI extension**, and whether it is supported, partial,
> planned or out of scope.


| Looking for                                                                  | Document                                                                                                                             |
| ---------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| Does it support X, and is X standard COBOL?                                  | [Support matrix](docs/cobol-support-matrix-en.md)                                                                                    |
| Which exact spelling of a statement is accepted + the NIST CCVS85 scoreboard | [Supported syntax reference](docs/cobol85-supported-syntax-en.md)                                                                    |
| What to test for each verb                                                   | [Verb test matrix](docs/cobol85-verb-test-matrix-en.md)                                                                              |
| How to build applications with it                                            | [Developer's guide](docs/developers-guide-en.md)                                                                                     |
| Web and Mobile applications, the Backend (version 2)                         | [Version 2 section](#version-2-web-and-mobile-applications) · [guide chapters 23–26](docs/developers-guide-en.md#23-web-and-mobile-applications) · [WASM specs index](specs/WASM-INDEX.md) |
| Visual Insights: dashboards and printed reports                              | [Visual Insights section](#visual-insights) · [guide chapter 27](docs/developers-guide-en.md#27-visual-insights) |
| Indexed files — format, internals, redb engine                              | [format](docs/indexed-file-format-en.md) · [internals](docs/indexed-file-internals-en.md) · [redb](docs/indexed-redb-engine-en.md) |
| SQL runtime · logging and metrics                                           | [database](docs/database-runtime-en.md) · [observability](docs/observability-en.md)                                                 |

![PowerRustCOBOL AI Agentic AI assistant architecture](docs/AI_Assistant_Architecture.jpg)

## Install a release

> ⚠️ **When PowerRustCOBOL needs Rust, it needs Rust 1.95.0: exactly that release, not a newer
> one and not an older one.** Since version 2.1 a Desktop Build takes the WebAssembly path by
> default and needs no Rust at all; Rust is needed for a project that takes the Cargo path (an
> `EXEC RUST` block, External Crates, the Debug button, or a construct the runner does not run
> yet) and for building PowerRustCOBOL from source. Every package carries libraries already
> compiled by Rust 1.95.0, which only that same compiler can use; with any other Rust release,
> your machine has to compile them all again, and a Cargo-path application takes a long time
> to compile the first time (later builds use the cache and are fast).

Download the package for your system from the
**[releases page](https://github.com/CloudLandBeta/PowerRustCOBOL/releases/latest)**
(currently [2.0.477](https://github.com/CloudLandBeta/PowerRustCOBOL/releases/tag/2.0.477)):

| System | Package |
| ------ | ------- |
| Windows x86_64 | `.msi` or `.zip` |
| macOS, Apple silicon (`aarch64`) or Intel (`x86_64`) | `.dmg` or `.tar.gz` |
| Linux x86_64 | `.deb`, `.rpm` or `.tar.gz` |

`SHA256SUMS` holds the checksum of every file. The files whose names end in
`-libs.tar.gz` need not be downloaded: a full build downloads them by itself when it
has to put back a library.

### Set Rust to 1.95.0

- **No Rust yet:** on its first start the IDE offers to install it, and installs exactly
  Rust 1.95.0. To install it yourself from [rustup.rs](https://rustup.rs), ask for that
  release:

  ```bash
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- --default-toolchain 1.95.0
  ```

  On Windows, run the rustup installer the same way:

  ```powershell
  rustup-init.exe --default-toolchain 1.95.0
  ```

- **Another Rust release already installed:** select 1.95.0 (the command downloads it
  when it is missing), then start the IDE again:

  ```bash
  rustup default 1.95.0
  ```

- **Check:** `rustc --version` must show `1.95.0`. When it does not, the IDE's
  **Output** panel says so, names both releases and gives the same command.
- Building a desktop application also needs the operating system's linker: see
  [Install the requirements](#1-install-the-requirements) below for each platform.
- A **Web** application needs no Rust: its player comes prebuilt. A Backend release
  binary and an Android package do need it (see
  [What each target needs](#what-each-target-needs)).

## Getting started

Get from a clean machine to the running IDE in four steps. For the full per-OS
walkthrough — package lists for Debian/Ubuntu, Fedora and Arch, where the
artifacts land, and what to do when the build fails — see
**[docs/BUILDING-en.md](docs/BUILDING-en.md)**.

### 1. Install the requirements


| Requirement                                    | Why                                                                                                                                    | Install                                                                                      |
| ---------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| **Rust toolchain**, **1.95.0** exactly          | builds the whole workspace; every release is built with exactly this one                                                              | [rustup.rs](https://rustup.rs), pinned as in [Set Rust to 1.95.0](#set-rust-to-1950)         |
| **Git**                                        | clone the repository                                                                                                                   | [git-scm.com](https://git-scm.com/downloads)                                                 |
| **A C toolchain + native GUI libraries**       | the platform linker Rust itself needs, two C dependencies (bundled SQLite and the Oniguruma regex engine), and the native file dialogs | see the per-OS notes below                                                                   |

There is **no Python, Node, JVM, CMake, NASM or C++ compiler** anywhere in the
build — a C compiler and a linker are the whole of it, and on every platform they
arrive with the package Rust already needs in order to link.

> ⚠️ **Rust and the linker can be needed *after* the IDE is built, too — on every
> platform, however you got the IDE.** PowerRustCOBOL designs forms and *runs*
> programs entirely on its own. A Desktop **Build** takes the WebAssembly path by
> default and needs neither; but a Build that takes the Cargo path compiles your
> project through `cargo`, and so does any **Run** of a program containing an
> `EXEC RUST` block. Those need the Rust toolchain **and** the platform's linker —
> so they are prerequisites of a released `.msi`, `.dmg`, `.deb` or `.rpm` just as
> much as of this repository. The IDE looks on its first run and names whatever is
> missing; everything else (the Form Designer, the editor, **Run**, the debugger,
> and a Build on the WebAssembly path) works without either. (A **Web**
> application's Build emits the WebAssembly module and copies the prebuilt player,
> so it needs no Rust toolchain either. The Android and iOS targets have
> prerequisites of their own, listed under
> [What each target needs](#what-each-target-needs).)

#### macOS

Install the **Xcode Command Line Tools**:

```bash
xcode-select --install
```

Then install Rust 1.95.0 from [rustup.rs](https://rustup.rs):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- --default-toolchain 1.95.0
```

Nothing else is needed — the Command Line Tools carry both the linker and the C
compiler.

#### Windows

**1. Install Visual Studio Build Tools**

Install the **Visual Studio Build Tools** with the **Desktop development with C++**
workload ([download](https://visualstudio.microsoft.com/downloads/#build-tools-for-visual-studio-2022)).

This single workload provides:

- `link.exe`
- The Windows SDK, which `rustc` requires for every Rust binary — with or without C code
- `cl.exe`, required by the two C dependencies

**2. Install Rust**

Install Rust from [rustup.rs](https://rustup.rs), asking for Rust 1.95.0. It selects
the MSVC toolchain automatically:

```powershell
rustup-init.exe --default-toolchain 1.95.0
```

Nothing else needs to be downloaded.

**3. Verify and build**

After both installations, open a normal PowerShell prompt and run:

```powershell
rustc --version
cargo build --release -p cobolt-ide -p cobolt-cli
```

#### Linux

**Debian or Ubuntu** — install the build tools and GUI/dialog libraries:

```bash
sudo apt update && sudo apt install -y \
    build-essential pkg-config \
    libgtk-3-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
    libxkbcommon-dev libssl-dev libasound2-dev
```

**Fedora** — install the equivalent packages:

- `gtk3-devel`
- `libxcb-devel`
- `libxkbcommon-devel`
- `openssl-devel`
- `alsa-lib-devel`
- `@development-tools`

**Then, on either — install Rust 1.95.0** from [rustup.rs](https://rustup.rs):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- --default-toolchain 1.95.0
```

`build-essential` / `@development-tools` is what provides `cc`, the linker Rust
drives. Without it even a pure-Rust program fails at the link step.

> **Important — TLS dependency**
>
> `libssl-dev` on Debian/Ubuntu and `openssl-devel` on Fedora are essential.
>
> HTTPS uses the operating system's TLS implementation:
>
> - **Windows:** Schannel
> - **macOS:** Security.framework
> - **Linux:** OpenSSL
>
> This avoids bundling a cryptographic library that would need to be compiled
> from C on every machine.

> **Sound dependency (Linux)**
>
> `libasound2-dev` on Debian/Ubuntu and `alsa-lib-devel` on Fedora: the sound
> built-ins (`AUDIO-PLAY` and its companions) reach the sound card through ALSA,
> and the IDE and `rcrun` always carry them. Windows (WASAPI) and macOS
> (CoreAudio) need nothing extra.

Verify Rust is ready:

```sh
rustc --version && cargo --version
```

### 2. Download the code

```sh
git clone https://github.com/CloudLandBeta/PowerRustCOBOL.git
cd PowerRustCOBOL
```

### 3. Build (downloads + compiles all dependencies)

```sh
cargo build
```

> The first build fetches every crate and compiles the workspace, so it takes a
> few minutes and the `target/` cache grows to ~1.5 GB. Later builds are
> incremental and fast. Run `cargo clean` to reclaim the space at any time.

### 4. Launch the IDE

```sh
cargo run -p cobolt-ide
```

> **Tip:** for the smoothest UI, run a release build: `cargo run --release -p cobolt-ide`
> (slower to compile the first time, much faster at runtime).

That's it — the **PowerRustCOBOL AI** window opens and you can start designing forms
and writing RustCOBOL. To work from the command line instead, see
[Run / check a program from the CLI](#run--check-a-program-from-the-cli-rcrun) below.

## The example project

The repository ships a complete, runnable application to read and take apart:
**`examples/PowerDemo3`** — **42 forms**, one for each control in the toolbox
plus a few general and Rust-integration demos, grouped the way the toolbox
groups them: 15 under `Common/`, 7 `Non-Visual/`, 6 `Graphics/`, 4 each in
`Containers/` and `Menus & Bars/`, 2 `General/`, and one apiece for `Charts/`,
`Data/` and `Rust/`.

Open it from **File ▸ Open Project** (`examples/PowerDemo3`) and run it: the
application starts on a sidebar form that reaches every demo. Each form also
runs on its own from the designer, so a single control can be tried in
isolation.

Its handlers are written in the extended dialect rather than the long form —
inline calls on a control, direct writes to a property, `::` chaining, block
literals — and 30 of the forms explain every line that uses an extension in all
six interface languages: 465 annotations apiece in English, Portuguese,
Spanish, French, Japanese and Chinese.

## Running applications

A PowerRustCOBOL AI **project** is a directory with a manifest plus its `.cbl`
sources and `.cfrm` forms. The IDE names the manifest after the project —
`PowerDemo3.project.toml` — while `rcrun` defaults to `cobolt.toml` when no path
is given; either name works, and the examples below use the `rcrun` default:

```toml
[project]
name = "MyApp"
version = "1.0.0"
main = "main.cbl"

[files]
sources = ["main.cbl"]
forms   = ["main-form.cfrm"]
assets  = []
```

### Launch the IDE

```sh
cargo run -p cobolt-ide
```

### Run / check a program from the CLI (`rcrun`)

```sh
# Run a COBOL program
cargo run -p cobolt-cli -- run main.cbl

# Parse + semantic analysis only (no execution)
cargo run -p cobolt-cli -- check main.cbl
```

### Generate a standalone binary

A **single console-only program** needs no `cobolt.toml` — just point `build` at
the `.cbl` file:

```sh
# Compile one source file → ./bin/<file-stem>  (native binary, next to the source)
cargo run -p cobolt-cli -- build hello.cbl
./bin/hello
```

For a **project** (multiple sources and/or forms), pass the manifest:

```sh
# From inside the project directory:
cargo run -p cobolt-cli -- build cobolt.toml
#   → produces ./bin/<app-name>  (self-contained native executable)
#   → plus ./bin/LICENSE, ./bin/NOTICE, ./bin/POWERRUSTCOBOL-NOTICE.txt

# Then just run it — no IDE, no source, no runtime install:
./bin/<app-name>
```

`rcrun build` decides by the argument: a `.cbl`/`.cob`/`.cbk`/`.cpy` file is a
standalone build (project metadata is synthesized from the file name); anything
else is treated as a `cobolt.toml` manifest. If the project has forms, the binary
launches the GUI application; otherwise it runs headless. The compressed AST and
forms are embedded inside the executable.

Since version 2.1 a Desktop build takes the WebAssembly path by default, and
`rcrun build` prints which path it took (`Path   : WebAssembly` or `Path   : Cargo,
because …`). `--cargo` forces the Cargo path, and `--no-machine-code` leaves the
program's machine code out of the file.

### Package a project for distribution

```sh
cargo run -p cobolt-cli -- package cobolt.toml --output myapp.zip
```

The zip bundles the manifest, sources, forms, assets, an optional runner, and the
required `LICENSE` / `NOTICE` / runtime-notice files.

> Prefer a short command? Build once with `cargo build --release` and use the produced
> `target/release/rcrun` binary directly: `rcrun run main.cbl`, `rcrun build cobolt.toml`, …

## Powered by PowerRustCOBOL AI
<!-- 📷 yesitiscobol.png — main.cbl`, `rcrun build cobolt.toml`, … ## Powered by PowerRustCOBOL AI […] Built something with PowerRustCOBOL AI? -->
<p align="center"><img src="assets/images/screenshots/yesitiscobol.png" alt="PowerDemo3's sidebar form in Preview: a navigation rail, toolbar groups, coloured buttons with icons, a progress bar, checkboxes, a switch, radio buttons, a knob, radial and donut gauges, a TreeView of the ALGOL language family, and a multiline text box beside a splitter" width="900"></p>


Built something with PowerRustCOBOL AI? Show it off — add the **"Powered by
PowerRustCOBOL AI"** badge to your application's **About box** (and, if you like, your
own README).

<p align="center">
  <img src="assets/images/made-with-powerrustcobol.png" alt="Powered by PowerRustCOBOL AI" width="320">
</p>

- Badge image: [`assets/images/made-with-powerrustcobol.png`](assets/images/made-with-powerrustcobol.png) (800×268, transparent PNG).
- Need it larger / for print? A high-resolution master is provided at
  [`assets/images/made-with-powerrustcobol.webp`](assets/images/made-with-powerrustcobol.webp)
  (6785×2270) — scale it down to whatever size you need.

Markdown:

```markdown
[![Powered by PowerRustCOBOL AI](assets/images/made-with-powerrustcobol.png)](https://github.com/CloudLandBeta/PowerRustCOBOL)
```

HTML:

```html
<a href="https://github.com/CloudLandBeta/PowerRustCOBOL">
  <img src="assets/images/made-with-powerrustcobol.png" alt="Powered by PowerRustCOBOL AI" width="320">
</a>
```

## COBOL-85 standard support

PowerRustCOBOL AI targets a **practical, application-oriented subset** of COBOL-85
plus visual RAD extensions. It is **not** (yet) a certified COBOL-85
implementation — and conformance here is **measured** against the official NIST
CCVS85 validation suite rather than asserted.

The full picture is one table per area, with a column for each origin
(**COBOL-85**, **COBOL 2002–2023/26**, **PowerRustCOBOL AI extension**) and a
status for every row:

> ### → [PowerRustCOBOL AI Support Matrix](docs/cobol-support-matrix-en.md)

It covers source format and program structure, the DATA DIVISION, every verb,
conditions and expressions, the complete intrinsic-function set, file
organizations, the INDEXED engine, runtime integrations, what is explicitly out
of scope, and the platform itself. For the exact accepted spelling of each
statement and the NIST scoreboard, see the
[supported-syntax reference](docs/cobol85-supported-syntax-en.md).

## Repository layout

PowerRustCOBOL AI is a Rust workspace. The internal build crates use a `cobolt-*` prefix
(build-only identifiers; the product is **PowerRustCOBOL AI**, the language **RustCOBOL**,
the CLI **rcrun**):


| Path              | Responsibility                                                                                               |
| ----------------- | ------------------------------------------------------------------------------------------------------------ |
| `specs/`          | Spec-driven development — steering docs, templates, per-feature `NNN-<slug>/` specs (`specs/README.md`) and the `WASM-NNN` series of version 2 (`specs/WASM-INDEX.md`). |
| `.claude/skills/` | Slash-command skills for the workflow (`/specify`, `/plan`, `/implement`, `/docsync`, …).                   |
| `docs/`           | Developer guide (English canonical), language reference, and internals docs.                                 |
| `tests/cobol/`    | COBOL integration programs exercised against the runtime.                                                    |
| `examples/`       | `PowerDemo3` — the 42-form demo application described above —, the Web and Mobile examples of version 2, and the [Visual Insights galleries](#gallery-of-dashboards) (`InsightGallery`, `PrintReports`). |
| `assets/web-player/` | The prebuilt player every Web and Mobile bundle carries (plain and threaded variants, and its on-demand parts). |


| Crate             | Responsibility                                                     |
| ----------------- | ------------------------------------------------------------------ |
| `cobolt-lexer`    | COBOL tokenizer (fixed + free form).                               |
| `cobolt-ast`      | AST node types.                                                    |
| `cobolt-parser`   | Recursive-descent parser.                                          |
| `cobolt-semantic` | Semantic analysis / diagnostics.                                   |
| `cobolt-runtime`  | Tree-walking interpreter, file I/O, SQL/HTTP/GUI built-ins.        |
| `cobolt-stdlib`   | Standard-library support.                                          |
| `cobolt-forms`    | `.cfrm` form model + XML serialization.                            |
| `cobolt-media`    | Animated-image (GIF/WebP/APNG) decode + playback for the Animator. |
| `cobolt-codegen`  | Form → RustCOBOL source generator.                                |
| `cobolt-compiler` | Embed-and-bundle single-binary compiler.                           |
| `cobolt-cli`      | The`rcrun` command-line tool.                                      |
| `cobolt-indexed`  | Indexed-file *definition* model — the `.cidx` XML the IDE edits.   |
| `cobolt-form-host`| The one form host, shared by `rcrun run-form` and built apps.      |
| `cobolt-dap`      | Wire-compatible Debug Adapter Protocol (client + adapter).         |
| `cobolt-agents`   | The agentic AI mesh: Grace, specialists, chunked KB / RAG.         |
| `cobolt-bench`    | Performance + allocation baseline harness.                         |
| `cobolt-ide`      | The PowerRustCOBOL AI desktop app (egui/eframe).                   |

Added with version 2 (Web and Mobile) and with the coding-agent and document work that came with it:

| Crate                   | Responsibility                                                                                          |
| ----------------------- | ------------------------------------------------------------------------------------------------------- |
| `cobolt-wasm`           | The WebAssembly generator: COBOL AST → one self-contained program module.                               |
| `cobolt-wasm-rt`        | The support routines the generated module links in (decimal arithmetic, moves, comparisons, display).   |
| `cobolt-wasm-abi`       | The ABI v1 contract between the program module, the player and the host page.                           |
| `cobolt-web-player`     | The player: draws any form in the browser and hosts the program module.                                 |
| `cobolt-web-bundle`     | The Web bundle assembler: host page, loader, manifest, CSP and isolation headers, a static dev server.  |
| `cobolt-web-preview`    | The headless web-view helper behind Preview, `render_form` and `run_form` on the web kinds.             |
| `cobolt-web-tests`      | Shared helpers and fixtures for the browser, Backend and module test runners.                           |
| `cobolt-server`         | The Backend server (WebSocket over TLS, bearer-token checks, exported programs) and its client.         |
| `cobolt-wire`           | The frontend–Backend contract: group layouts, the COBOL group ⇄ JSON mapping, the wire protocol.        |
| `cobolt-mobile-shell`   | The mobile shell (Tauri 2) that hosts a Mobile application on Android and iOS.                          |
| `cobolt-graphics`       | Canvas 2D/3D and the graphics objects (ImageBuffer, Plot, Scene3D, Physics2D, Physics3D), in pure Rust. |
| `cobolt-graphics-wire`  | The display-list wire format shared by the interpreter, the player and the host.                        |
| `cobolt-decimal`        | The exact decimal kernel shared by the interpreter and the WebAssembly routines.                        |
| `cobolt-numedit`        | The numeric-edited `PICTURE` engine shared by the form painter, the interpreter and WebAssembly.        |
| `cobolt-format`         | Locale-aware number formatting (`FORMAT` / `LOCALE`).                                                   |
| `cobolt-project-tools`  | The coding-agent tool set over a project, served by `rcrun mcp` (stdio) and the IDE (HTTP).             |
| `cobolt-mcp`            | A wire-compatible Model Context Protocol: JSON-RPC framing, types and server.                           |
| `cobolt-kb`             | The application Knowledge Base: chunking, embedding, a shared index, search.                            |
| `cobolt-docs`           | Document import for applications: Office, OpenDocument, PDF, HTML, tables and archives to Markdown.     |
| `cobolt-os-blur`        | Native window calls: the desktop blur behind a window and window groups that move as one.               |

```sh
# Build everything
cargo build

# Run the test suite
cargo test
```

## License

PowerRustCOBOL AI is licensed under the **Apache License, Version 2.0**.

Applications, source code, forms, assets, project files, binaries, and packages **created
by users** with PowerRustCOBOL AI are owned by their respective authors and may be licensed
under any terms they choose, including proprietary commercial terms.

PowerRustCOBOL AI's own components (runtime, standard library, compiler support code,
generated support modules, form-engine components, templates, helper libraries, and any
other PowerRustCOBOL AI-provided components bundled with a user application) remain
PowerRustCOBOL AI components licensed under the Apache License, Version 2.0. Distributions
that include them must preserve the required copyright, license, attribution, and NOTICE
information.

See [`LICENSE`](LICENSE), [`NOTICE`](NOTICE), and [`docs/licensing/`](docs/licensing/)
(runtime license, generated-code policy, third-party notices, and per-file header
templates) for the full details.
