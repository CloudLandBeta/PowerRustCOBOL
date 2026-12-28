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
      *> INSIGHT-PRINT: prints a page of an insight as PDF files, with the rows the caller may see
      *> (spec 117 §12.7).
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSIGHT-PRINT.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 INSIGHT-QUERY.
          05 IQ-CONTRACT PIC 9(3).              *> 3
          05 IQ-INSIGHT PIC X(64).              *> the insight's id
          05 IQ-VERSION PIC X(16).              *> draft or the version number
          05 IQ-PAGE PIC X(64).                 *> the page's id
          05 IQ-VISUAL PIC X(64).               *> the visual's id, or the paper row source
          05 IQ-FILTERS-LEN PIC 9(6).           *> the length of IQ-FILTERS in use
          05 IQ-FILTERS PIC X(16000).           *> the slicers and selections, JSON
       01 INSIGHT-ANSWER.
          05 IA-STATUS PIC X(2).                *> 00 rows, 10 rows left out, 20 no rows, 90 refused or failed
          05 IA-TRUNCATED PIC X(1).             *> Y when rows were left out to fit IA-JSON
          05 IA-MESSAGE PIC X(256).             *> why, or what the service added
          05 IA-JSON-LEN PIC 9(9).              *> the length of IA-JSON in use
          05 IA-JSON PIC X(262144).             *> {"columns":[...],"rows":[[...]]}
       LINKAGE SECTION.
       01 LK-INSIGHT PIC X(64).
       01 LK-PAGE PIC X(64).
       01 LK-FORMAT PIC X(3).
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
       01 INSIGHT-PRINT-RESULT.
          05 IT-STATUS PIC X(2).                *> 00 printed, 20 no rows to split, 90 refused or failed
          05 IT-MESSAGE PIC X(256).             *> why, or what did not print as asked
          05 IT-SHEETS PIC 9(9).
          05 IT-FILES PIC 9(9).
          05 IT-PATH PIC X(256).                *> the file, or the folder of a split

       PROCEDURE DIVISION USING LK-INSIGHT LK-PAGE LK-FORMAT INSIGHT-PRINT-REQUEST INSIGHT-PRINT-RESULT.
       MAIN-PARA.
           INITIALIZE INSIGHT-PRINT-RESULT
           COBOL::"INSIGHT-PRINT-OPEN" ( LK-INSIGHT LK-PAGE LK-FORMAT INSIGHT-PRINT-REQUEST "." INSIGHT-QUERY IT-STATUS IT-MESSAGE )
      *> The rows, as many at a time as an answer holds.
           PERFORM UNTIL IT-STATUS NOT = "00"
               CALL "INSIGHT-SERVICE" USING INSIGHT-QUERY RETURNING INSIGHT-ANSWER
               COBOL::"INSIGHT-PRINT-ROWS" ( IA-STATUS IA-MESSAGE IA-JSON INSIGHT-QUERY IT-STATUS IT-MESSAGE )
           END-PERFORM
           IF IT-STATUS = "10"
               COBOL::"INSIGHT-PRINT-WRITE" ( IT-STATUS IT-MESSAGE IT-SHEETS IT-FILES IT-PATH )
           END-IF
           GOBACK.
