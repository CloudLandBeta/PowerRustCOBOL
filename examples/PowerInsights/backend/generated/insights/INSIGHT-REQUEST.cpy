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
      *> INSIGHT-REQUEST (contract 1): one data program's part of a checked query.
       01 INSIGHT-REQUEST.
          05 IR-CONTRACT PIC 9(3).              *> 1
          05 IR-SOURCE PIC X(30).               *> the data source's name
          05 IR-FIELD-COUNT PIC 9(3).
          05 IR-FIELD PIC X(30) OCCURS 64 TIMES. *> the logical columns to read
          05 IR-FILTER-COUNT PIC 9(3).
          05 IR-FILTER OCCURS 32 TIMES.
             10 IR-F-FIELD PIC X(30).
             10 IR-F-OP PIC X(4).               *> EQ NE LT LE GT GE IN BTW
             10 IR-F-VALUE PIC X(256).          *> IN: the values separated by X"09"
          05 IR-GROUP-COUNT PIC 9(3).
          05 IR-GROUP PIC X(30) OCCURS 16 TIMES.
          05 IR-LIMIT PIC 9(9).                 *> 0: no limit
          05 IR-USER PIC X(128).                *> for the data program's own checks and audit
