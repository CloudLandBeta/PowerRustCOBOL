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
      *> INSIGHT-PRINT-REQUEST: how INSIGHT-PRINT prints a page.
       01 INSIGHT-PRINT-REQUEST.
          05 IP-VERSION PIC X(16).              *> live when blank, a version number, or draft
          05 IP-FOLDER PIC X(256).              *> in data/: a folder, or a .pdf file; its own when blank
          05 IP-SPLIT-BY PIC X(30).             *> a file for each value of this field
          05 IP-LANGUAGE PIC X(16).             *> how numbers and dates are written; en-US when blank
          05 IP-FILTER-COUNT PIC 9(3).
          05 IP-FILTER OCCURS 16 TIMES.
             10 IP-F-FIELD PIC X(30).
             10 IP-F-VALUES PIC X(256).         *> values separated by commas, or FROM..TO
          05 IP-PARAM-COUNT PIC 9(3).
          05 IP-PARAM OCCURS 16 TIMES.
             10 IP-P-NAME PIC X(30).            *> a parameter of the insight
             10 IP-P-VALUES PIC X(256).         *> its value, or values separated by commas
