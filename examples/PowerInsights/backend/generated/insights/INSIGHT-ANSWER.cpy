      *> ───────────────────────────────────────────────────────────
      *>  This code was generated automatically by PowerRustCOBOL RAD.
      *>
      *>  DO NOT MODIFY IT DIRECTLY: it is regenerated on every Build,
      *>  Run and Check of the project, so manual edits are lost. It
      *>  is the Visual Insights data contract; change the project's
      *>  data sources and semantic model instead.
      *>
      *>  PowerRustCOBOL and its components are distributed under the
      *>  Apache 2.0 License.
      *> ───────────────────────────────────────────────────────────
      *> INSIGHT-ANSWER: what INSIGHT-SERVICE answers the page.
       01 INSIGHT-ANSWER.
          05 IA-STATUS PIC X(2).                *> 00 rows, 10 rows left out, 20 no rows, 90 refused or failed
          05 IA-TRUNCATED PIC X(1).             *> Y when rows were left out to fit IA-JSON
          05 IA-MESSAGE PIC X(256).             *> why, or what the service added
          05 IA-STATEMENT PIC X(16000).         *> the statement run, in canonical SQL
          05 IA-JSON-LEN PIC 9(9).              *> the length of IA-JSON in use
          05 IA-JSON PIC X(262144).             *> {"columns":[...],"rows":[[...]]}
