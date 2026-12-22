// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The connectors the product can write (spec 118 T22, Q2): open services, their terms read at their own sites on
//! 2026-12-22, and a blank one to fill in. *Add Outside Service…* and the agents' `connector_add` write them with
//! [`crate::insight_reference::add_connector`]; from then on the file is the developer's.
//!
//! Not here, and why: **Wikidata** (CC0) refuses requests that do not name their operator and a way to reach them, which
//! only the developer can write; the **public Nominatim server**, whose policy does not take regular or systematic
//! geocoding, so that connector asks a server of the developer's own.

/// One connector the product can write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    /// What `connector_add` calls it; also the connector's name.
    pub id: &'static str,
    /// What the IDE calls it.
    pub title: &'static str,
    pub text: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset { id: "gleif", title: "GLEIF: a company's details from its LEI", text: GLEIF },
    Preset { id: "nominatim", title: "Nominatim: coordinates from an address, on your own server", text: NOMINATIM },
    Preset { id: "claude_model", title: "AI model: columns Claude works out from a text", text: CLAUDE },
    Preset { id: "local_model", title: "AI model: the same, with Ollama on your own computer or server", text: LOCAL },
    Preset { id: "my_service", title: "Blank: describe another service", text: BLANK },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

const GLEIF: &str = r#"# An outside service an Enrich step asks. It is asked only while the Backend refreshes a materialized query.
# GLEIF publishes these data under CC0. Its terms ask that nothing suggest GLEIF supports or endorses your application.
format = 1
name = "gleif"
label = "Company name, country and status from a Legal Entity Identifier (LEI)"
sends_to = "GLEIF"
licence = "CC0-1.0"
url = "https://www.gleif.org/en/meta/lei-data-terms-of-use"

[request]
url = "https://api.gleif.org/api/v1/lei-records?filter%5Blei%5D={lei}&page%5Bsize%5D=200"
batch = 100
per_minute = 30

[[inputs]]
name = "lei"

[response]
items = "/data"
about = "/id"

[[outputs]]
name = "legal_name"
from = "/attributes/entity/legalName/name"
sensitivity = "none"

[[outputs]]
name = "legal_country"
from = "/attributes/entity/legalAddress/country"
sensitivity = "none"

[[outputs]]
name = "jurisdiction"
from = "/attributes/entity/jurisdiction"
sensitivity = "none"

[[outputs]]
name = "entity_status"
from = "/attributes/entity/status"
sensitivity = "none"

[[outputs]]
name = "registration_status"
from = "/attributes/registration/status"
sensitivity = "none"

[[outputs]]
name = "legal_form"
from = "/attributes/entity/legalForm/id"
sensitivity = "none"
"#;

const NOMINATIM: &str = r#"# An outside service an Enrich step asks. It is asked only while the Backend refreshes a materialized query.
# It asks a Nominatim server of your own (https://nominatim.org, port 8080 in its container image): the public server's
# policy does not take regular geocoding. For a server on another machine without HTTPS, add plain_http = true below.
# Where somebody lives is personal data: lower the sensitivity only for addresses that are not people's.
format = 1
name = "nominatim"
label = "Latitude, longitude and postal code from an address"
sends_to = "your Nominatim server"
licence = "ODbL-1.0"
url = "https://www.openstreetmap.org/copyright"
attribution = "© OpenStreetMap contributors, ODbL 1.0"

[request]
url = "http://localhost:8080/search?q={address}&format=jsonv2&limit=1&addressdetails=1"
per_minute = 600

[[inputs]]
name = "address"

[response]
record = "/0"

[[outputs]]
name = "latitude"
type = "decimal"
from = "/lat"
sensitivity = "personal"

[[outputs]]
name = "longitude"
type = "decimal"
from = "/lon"
sensitivity = "personal"

[[outputs]]
name = "found_address"
from = "/display_name"
sensitivity = "personal"

[[outputs]]
name = "postal_code"
from = "/address/postcode"
sensitivity = "personal"

[[outputs]]
name = "country"
from = "/address/country_code"
sensitivity = "none"
"#;

const CLAUDE: &str = r#"# A language model an Enrich step asks. It is asked only while the Backend refreshes a materialized query, and each
# distinct value once until its answer expires. Every request is billed to your Anthropic account.
# Anthropic receives the mapped values: check that its terms and data retention suit them before you send personal data.
format = 1
name = "claude_model"
label = "What a customer's message is about"
sends_to = "Anthropic"
url = "https://www.anthropic.com/legal/commercial-terms"

[model]
api = "anthropic"
url = "https://api.anthropic.com/v1"
id = "claude-opus-5-6"
# How much it thinks before it answers. Remove it for a model that does not have the setting.
effort = "low"
# The key is read from this environment variable of the Backend, never from this file.
auth = { env = "ANTHROPIC_API_KEY", header = "x-api-key" }
rows = 20
instruction = """
Each row is a message a customer sent to our shop. Say what it is about.
"""

[[inputs]]
name = "message"

[[outputs]]
name = "topic"
about = "What the customer writes about"
# The only values the column takes. Left out, the model writes its own words.
values = ["order", "delivery", "payment", "fault", "question", "praise", "other"]

[[outputs]]
name = "unhappy"
type = "boolean"
about = "Whether the customer is unhappy with us"
"#;

const LOCAL: &str = r#"# A language model an Enrich step asks, on an Ollama server of your own (https://ollama.com): with this address the values
# do not leave the computer the Backend runs on. It is asked only while the Backend refreshes a materialized query.
# Ollama's cloud models do not hold their answers to a list of values: use a model that runs locally.
# For a server on another machine without HTTPS, add plain_http = true under [model].
format = 1
name = "local_model"
label = "What a customer's message is about"
sends_to = "your Ollama server"

[model]
api = "openai"
url = "http://localhost:11434/v1"
id = "gemma4:e2b"
rows = 5
per_minute = 600
timeout_seconds = 300
instruction = """
Each row is a message a customer sent to our shop. Say what it is about.
"""

[[inputs]]
name = "message"

[[outputs]]
name = "topic"
about = "What the customer writes about"
# The only values the column takes. Left out, the model writes its own words.
values = ["order", "delivery", "payment", "fault", "question", "praise", "other"]

[[outputs]]
name = "unhappy"
type = "boolean"
about = "Whether the customer is unhappy with us"
"#;

const BLANK: &str = r#"# An outside service an Enrich step asks. It is asked only while the Backend refreshes a materialized query.
# Its key never goes in this file: name the environment variable of the Backend that holds it.
format = 1
name = "my_service"
label = "What it adds, from what"
# Who receives the values: shown in the Studio before anything is sent.
sends_to = "Example Company"
licence = ""
url = "https://example.com/terms"

[request]
# {id} is replaced by the value of the input of that name.
url = "https://api.example.com/v1/items/{id}"
per_minute = 60
timeout_seconds = 30
# auth = { env = "MY_SERVICE_KEY", header = "Authorization", prefix = "Bearer " }
# Several values in one request, separated by commas; then [response] says where the records are:
# batch = 50

[[inputs]]
name = "id"

[response]
# Where the record is in the answer, as a JSON pointer; the whole answer when left out.
# record = "/data"
# For a batch: the list of records, and inside each the value it is about.
# items = "/data"
# about = "/id"

[[outputs]]
name = "description"
# A JSON pointer inside the record.
from = "/description"
# none, internal, personal or special. Left out, it is judged from the column's name.
# sensitivity = "none"
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_insight::enrich::connector::Connector;

    #[test]
    fn every_preset_is_a_connector_of_its_own_name() {
        for p in PRESETS {
            let c = Connector::from_toml(p.text).unwrap_or_else(|e| panic!("{}: {e}", p.id));
            assert_eq!(c.name, p.id);
        }
        // What the blank one shows commented out is right too.
        let all = BLANK
            .replace("# auth =", "auth =")
            .replace("# batch =", "batch =")
            .replace("# items =", "items =")
            .replace("# about =", "about =")
            .replace("# sensitivity =", "sensitivity =");
        let c = Connector::from_toml(&all).unwrap_or_else(|e| panic!("{e}"));
        assert!(c.auth().is_some() && c.request.unwrap().batch == 50);
        assert!(Connector::from_toml(&BLANK.replace("# record =", "record =")).is_ok());
    }

    /// The Developer's Guide shows a file that reads, whose members do what its table says.
    #[test]
    fn the_guides_connector_reads() {
        let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md")).unwrap();
        let shown = guide.split("```toml\n").skip(1).filter_map(|t| t.split("```").next()).find(|t| t.contains("sends_to")).expect("the Guide shows a connector");
        let c = Connector::from_toml(shown).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((c.name.as_str(), c.request.as_ref().unwrap().batch, c.auth().unwrap().env.as_str()), ("ratings", 50, "RATINGS_KEY"));
        // And a model.
        let shown = guide.split("```toml\n").skip(1).filter_map(|t| t.split("```").next()).find(|t| t.contains("[model]")).expect("the Guide shows a model");
        let c = Connector::from_toml(shown).unwrap_or_else(|e| panic!("{e}"));
        assert!(c.model.is_some() && c.auth().is_some());
    }
}
