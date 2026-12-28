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
      *> INSIGHT-DELIVERY: a subscription's files, for the program its deliver names.
       01 INSIGHT-DELIVERY.
          05 IV-SUBSCRIPTION PIC X(64).
          05 IV-RECIPIENT PIC X(256).           *> the name of its recipient
          05 IV-INSIGHT PIC X(64).
          05 IV-VERSION PIC X(16).              *> a version number, or draft
          05 IV-PAGE PIC X(64).                 *> the name on the page's tab
          05 IV-TIME PIC X(16).                 *> the time it is for: 2026-12-28 07:30
          05 IV-ALERT PIC X.                    *> Y when its condition holds, N for a page with none
          05 IV-ROWS PIC 9(9).
          05 IV-FILE-COUNT PIC 9(3).
          05 IV-FILE PIC X(512) OCCURS 50 TIMES. *> whole paths
