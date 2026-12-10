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
      *> DS-TICKETS: the data program of the CSV data source TICKETS (spec 117 §7.3). It reads the file line by
      *> line and hands the fields the request names to the runner.
       IDENTIFICATION DIVISION.
       PROGRAM-ID. DS-TICKETS.
       ENVIRONMENT DIVISION.
       INPUT-OUTPUT SECTION.
       FILE-CONTROL.
           SELECT DS-TICKETS-FILE ASSIGN TO "data/tickets-2026.csv"
               ORGANIZATION IS LINE SEQUENTIAL
               FILE STATUS IS WS-FS.
       DATA DIVISION.
       FILE SECTION.
       FD DS-TICKETS-FILE
           RECORD IS VARYING IN SIZE FROM 0 TO 65536 CHARACTERS
           DEPENDING ON WS-REC-LEN.
       01 DS-TICKETS-REC PIC X(65536).
       WORKING-STORAGE SECTION.
       01 WS-FS PIC X(2).
       01 WS-REC-LEN PIC 9(9).
       01 WS-REC-FROM PIC 9(9).
       01 WS-OPENED PIC X(1).
       01 WS-EOF PIC X(1).
       01 WS-EMPTY PIC X(1).
       01 WS-FIRST PIC X(1).
       01 WS-LINE PIC X(131072).
       01 WS-LINE-LEN PIC 9(9).
       01 WS-QUOTES PIC 9(9).
       01 WS-I PIC 9(9).
       01 WS-CH PIC X(1).
       01 WS-IN-QUOTES PIC X(1).
       01 WS-C PIC 9(5).
       01 WS-CELL-COUNT PIC 9(5).
       01 WS-CELLS.
           05 WS-CELL OCCURS 256 TIMES.
               10 WS-CELL-TEXT PIC X(1024).
               10 WS-CELL-LEN PIC 9(9).
       01 WS-HEADER-COUNT PIC 9(5).
       01 WS-HEADERS.
           05 WS-HEADER PIC X(1024) OCCURS 256 TIMES.
       01 WS-WANTED PIC X(1024).
       01 WS-POSITION PIC 9(5).
       01 WS-FIELDS.
           05 WS-FIELD OCCURS 64 TIMES.
               10 WS-FIELD-POS PIC 9(5).
               10 WS-FIELD-TEXT PIC X(1).
       01 WS-FILTER-COUNT PIC 9(3).
       01 WS-FILTERS.
           05 WS-FILTER OCCURS 32 TIMES.
               10 WS-FILTER-POS PIC 9(5).
               10 WS-FILTER-N PIC 9(3).
               10 WS-FILTER-VALUE PIC X(256) OCCURS 32 TIMES.
       01 WS-MATCH PIC X(1).
       01 WS-HIT PIC X(1).
       01 WS-LIMITED PIC X(1).
       01 WS-NAME PIC X(30).
       01 WS-COLUMN PIC X(4000).
       01 WS-TEXT PIC X(1).
       01 WS-ORDINAL PIC 9(3).
       01 WS-F PIC 9(3).
       01 WS-V PIC 9(3).
       01 WS-K PIC 9(5).
       01 WS-N PIC 9(3).
       01 WS-PUSHED PIC 9(3).
       01 WS-ITEM PIC X(256).
       01 WS-AT PIC 9(9).
       01 WS-HANDED PIC 9(9).
       01 WS-ROW PIC X(131072).
       01 WS-ROW-PTR PIC 9(9).
       01 WS-ROW-USED PIC 9(9) VALUE 0.
       01 WS-ROW-STATUS PIC X(2).
       01 WS-VALUE PIC X(1024).
       01 WS-VALUE-LEN PIC 9(5).
       01 WS-PIECE PIC X(1024).
       01 WS-PIECE-LEN PIC 9(5).
       01 WS-DELIM PIC X(1).
       01 WS-SPECIAL PIC 9(9).
       01 WS-LONG PIC X(1).
       01 WS-DONE PIC X(1).
       LINKAGE SECTION.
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
       01 INSIGHT-RESULT.
          05 IS-STATUS PIC X(2).                *> 00 ok, 10 partial, 90 error
          05 IS-MESSAGE PIC X(256).
          05 IS-PUSHED-DOWN PIC X(1).           *> Y = filters were applied at the source
          05 IS-BATCH-HANDLE PIC 9(9).          *> INSIGHT-ROW's handle; \N is NULL

       PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
       MAIN-PARA.
           MOVE "00" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           MOVE "N" TO IS-PUSHED-DOWN WS-LONG WS-OPENED WS-EOF WS-EMPTY WS-LIMITED
           MOVE "Y" TO WS-FIRST
           MOVE 0 TO WS-HANDED WS-HEADER-COUNT WS-FILTER-COUNT
           OPEN INPUT DS-TICKETS-FILE
           IF WS-FS NOT = "00"
               PERFORM FILE-FAILED
           ELSE
               MOVE "Y" TO WS-OPENED
           END-IF
      *> The header: each column's name, upper-cased, for FIND-POSITION.
           IF IS-STATUS = "00"
               PERFORM READ-LINE
               IF WS-EOF = "Y"
                   MOVE "Y" TO WS-EMPTY
               ELSE
                   PERFORM SPLIT-LINE
                   MOVE WS-CELL-COUNT TO WS-HEADER-COUNT
                   PERFORM VARYING WS-C FROM 1 BY 1 UNTIL WS-C > WS-CELL-COUNT
                       MOVE SPACES TO WS-HEADER (WS-C)
                       IF WS-CELL-LEN (WS-C) > 0
                           MOVE WS-CELL-LEN (WS-C) TO WS-K
                           MOVE FUNCTION UPPER-CASE (WS-CELL-TEXT (WS-C) (1:WS-K)) TO WS-HEADER (WS-C)
                       END-IF
                   END-PERFORM
               END-IF
           END-IF
           IF IS-STATUS = "00" AND WS-EMPTY = "N"
               PERFORM PLAN-FIELDS
           END-IF
           IF IS-STATUS = "00" AND WS-EMPTY = "N"
               PERFORM PLAN-FILTERS
           END-IF
           IF IS-STATUS = "00" AND WS-EMPTY = "N"
               PERFORM READ-ROWS
           END-IF
           IF WS-OPENED = "Y"
               CLOSE DS-TICKETS-FILE
           END-IF
           GOBACK.
      *> Each field's column in the line, and whether it is text.
       PLAN-FIELDS.
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00"
                   PERFORM FIND-POSITION
                   MOVE WS-POSITION TO WS-FIELD-POS (WS-F)
                   MOVE WS-TEXT TO WS-FIELD-TEXT (WS-F)
               END-IF
           END-PERFORM.
      *> The column a logical field reads, whether it is text, and its place; 90 for a field the source does not have.
       FIND-COLUMN.
           MOVE "N" TO WS-TEXT
           MOVE 0 TO WS-ORDINAL
           EVALUATE WS-NAME
               WHEN "cust_id"
                   MOVE "cust_id" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 1 TO WS-ORDINAL
               WHEN "month"
                   MOVE "month" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 2 TO WS-ORDINAL
               WHEN "channel"
                   MOVE "channel" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 3 TO WS-ORDINAL
               WHEN "csat"
                   MOVE "csat_score" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 4 TO WS-ORDINAL
               WHEN OTHER
                   MOVE "90" TO IS-STATUS
                   MOVE SPACES TO IS-MESSAGE
                   STRING "The data source TICKETS has no field " DELIMITED BY SIZE
                       FUNCTION TRIM (WS-NAME) DELIMITED BY SIZE
                       "." DELIMITED BY SIZE
                       INTO IS-MESSAGE
                   END-STRING
           END-EVALUATE.
       FIND-POSITION.
           MOVE 0 TO WS-POSITION
           MOVE FUNCTION UPPER-CASE (WS-COLUMN) TO WS-WANTED
           PERFORM VARYING WS-C FROM 1 BY 1 UNTIL WS-C > WS-HEADER-COUNT OR WS-POSITION > 0
               IF WS-HEADER (WS-C) = WS-WANTED
                   MOVE WS-C TO WS-POSITION
               END-IF
           END-PERFORM
           IF WS-POSITION = 0
               MOVE "90" TO IS-STATUS
               MOVE SPACES TO IS-MESSAGE
               STRING "The file of the data source TICKETS has no column for the field " DELIMITED BY SIZE
                   FUNCTION TRIM (WS-NAME) DELIMITED BY SIZE
                   "." DELIMITED BY SIZE
                   INTO IS-MESSAGE
               END-STRING
           END-IF.
      *> EQ and IN filters on text columns, applied to each line; with all of them applied, IR-LIMIT rows at most.
       PLAN-FILTERS.
           MOVE 0 TO WS-PUSHED
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FILTER-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-F-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00" AND WS-TEXT = "Y"
                  AND (IR-F-OP (WS-F) = "EQ" OR IR-F-OP (WS-F) = "IN")
                   PERFORM FIND-POSITION
                   IF IS-STATUS = "00"
                       ADD 1 TO WS-FILTER-COUNT WS-PUSHED
                       MOVE WS-POSITION TO WS-FILTER-POS (WS-FILTER-COUNT)
                       MOVE 0 TO WS-FILTER-N (WS-FILTER-COUNT)
                       MOVE 1 TO WS-AT
                       PERFORM UNTIL WS-AT > 256 OR WS-FILTER-N (WS-FILTER-COUNT) = 32
                           ADD 1 TO WS-FILTER-N (WS-FILTER-COUNT)
                           MOVE WS-FILTER-N (WS-FILTER-COUNT) TO WS-V
                           MOVE SPACES TO WS-FILTER-VALUE (WS-FILTER-COUNT WS-V)
                           UNSTRING IR-F-VALUE (WS-F) DELIMITED BY X"09"
                               INTO WS-FILTER-VALUE (WS-FILTER-COUNT WS-V) WITH POINTER WS-AT
                           END-UNSTRING
                       END-PERFORM
                   END-IF
               END-IF
           END-PERFORM
           IF IS-STATUS = "00" AND WS-PUSHED = IR-FILTER-COUNT
               MOVE "Y" TO IS-PUSHED-DOWN
               IF IR-LIMIT > 0
                   MOVE "Y" TO WS-LIMITED
               END-IF
           END-IF.
      *> Each line: split, filtered, and its fields handed to the runner.
       READ-ROWS.
           MOVE "N" TO WS-DONE
           PERFORM UNTIL WS-DONE = "Y"
               PERFORM READ-LINE
               IF WS-EOF = "Y"
                   MOVE "Y" TO WS-DONE
               ELSE
                   IF WS-LINE-LEN > 0 AND IS-STATUS = "00"
                       PERFORM SPLIT-LINE
                   END-IF
                   IF WS-LINE-LEN > 0 AND IS-STATUS = "00"
                       PERFORM MATCH-FILTERS
                       IF WS-MATCH = "Y"
                           PERFORM HAND-ROW
                       END-IF
                   END-IF
               END-IF
               IF IS-STATUS NOT = "00"
                   MOVE "Y" TO WS-DONE
               END-IF
               IF WS-LIMITED = "Y" AND WS-HANDED NOT < IR-LIMIT
                   MOVE "Y" TO WS-DONE
               END-IF
           END-PERFORM.
      *> One line of values: a record, and the next ones while a quoted value is open (an odd number of quotes).
       READ-LINE.
           MOVE 0 TO WS-LINE-LEN
           PERFORM READ-RECORD
           IF WS-EOF = "N"
               PERFORM ADD-RECORD
               MOVE 0 TO WS-QUOTES
               IF WS-LINE-LEN > 0
                   INSPECT WS-LINE (1:WS-LINE-LEN) TALLYING WS-QUOTES FOR ALL X"22"
               END-IF
               PERFORM UNTIL FUNCTION MOD (WS-QUOTES, 2) = 0 OR WS-EOF = "Y" OR IS-STATUS NOT = "00"
                   PERFORM READ-RECORD
                   IF WS-EOF = "N"
                       IF WS-LINE-LEN < 131072
                           ADD 1 TO WS-LINE-LEN
                           MOVE X"0A" TO WS-LINE (WS-LINE-LEN:1)
                       END-IF
                       PERFORM ADD-RECORD
                       MOVE 0 TO WS-QUOTES
                       INSPECT WS-LINE (1:WS-LINE-LEN) TALLYING WS-QUOTES FOR ALL X"22"
                   END-IF
               END-PERFORM
               MOVE "N" TO WS-EOF
           END-IF.
       READ-RECORD.
           READ DS-TICKETS-FILE
               AT END
                   MOVE "Y" TO WS-EOF
           END-READ
           IF WS-EOF = "N" AND WS-FS NOT = "00"
               MOVE "Y" TO WS-EOF
               PERFORM FILE-FAILED
           END-IF.
      *> The record onto the line: a byte-order mark first in the file and a carriage return last are not data. The mark is
      *> known by its first byte, X"EF" (ORD 240): the interpreter reads a reference to the 2nd or 3rd byte of a character
      *> as the whole character, so X"EFBBBF" cannot be compared byte by byte on both engines.
       ADD-RECORD.
           MOVE 1 TO WS-REC-FROM
           IF WS-FIRST = "Y"
               MOVE "N" TO WS-FIRST
               IF WS-REC-LEN NOT < 3 AND FUNCTION ORD (DS-TICKETS-REC (1:1)) = 240
                   MOVE 4 TO WS-REC-FROM
               END-IF
           END-IF
           IF WS-REC-LEN NOT < WS-REC-FROM AND DS-TICKETS-REC (WS-REC-LEN:1) = X"0D"
               SUBTRACT 1 FROM WS-REC-LEN
           END-IF
           IF WS-REC-LEN = 65536
               MOVE "90" TO IS-STATUS
               MOVE "A line of the data source TICKETS's file is longer than 65536 bytes." TO IS-MESSAGE
           ELSE
               IF WS-REC-LEN NOT < WS-REC-FROM
                   COMPUTE WS-K = WS-REC-LEN - WS-REC-FROM + 1
                   IF WS-LINE-LEN + WS-K > 131072
                       MOVE "90" TO IS-STATUS
                       MOVE "A line of the data source TICKETS's file is longer than 65536 bytes." TO IS-MESSAGE
                   ELSE
                       MOVE DS-TICKETS-REC (WS-REC-FROM:WS-K) TO WS-LINE (WS-LINE-LEN + 1:WS-K)
                       ADD WS-K TO WS-LINE-LEN
                   END-IF
               END-IF
           END-IF.
      *> The line's values into WS-CELL: UNSTRING when it holds no quote, else one character at a time.
       SPLIT-LINE.
           MOVE 0 TO WS-QUOTES
           INSPECT WS-LINE (1:WS-LINE-LEN) TALLYING WS-QUOTES FOR ALL X"22"
           IF WS-QUOTES = 0
               PERFORM SPLIT-PLAIN
           ELSE
               PERFORM SPLIT-QUOTED
           END-IF.
       SPLIT-PLAIN.
           MOVE 0 TO WS-CELL-COUNT
           MOVE 1 TO WS-AT
           PERFORM UNTIL WS-AT > WS-LINE-LEN OR IS-STATUS NOT = "00"
               PERFORM NEW-CELL
               IF IS-STATUS = "00"
                   MOVE 0 TO WS-K
                   UNSTRING WS-LINE (1:WS-LINE-LEN) DELIMITED BY X"2C"
                       INTO WS-CELL-TEXT (WS-CELL-COUNT) COUNT IN WS-K
                       WITH POINTER WS-AT
                   END-UNSTRING
                   MOVE WS-K TO WS-CELL-LEN (WS-CELL-COUNT)
                   IF WS-K > 1024
                       PERFORM VALUE-TOO-LONG
                   END-IF
               END-IF
           END-PERFORM
      *> A delimiter last on the line ends with an empty value.
           IF IS-STATUS = "00" AND WS-LINE (WS-LINE-LEN:1) = X"2C"
               PERFORM NEW-CELL
           END-IF.
       SPLIT-QUOTED.
           MOVE 0 TO WS-CELL-COUNT
           PERFORM NEW-CELL
           MOVE "N" TO WS-IN-QUOTES
           PERFORM VARYING WS-I FROM 1 BY 1 UNTIL WS-I > WS-LINE-LEN OR IS-STATUS NOT = "00"
               MOVE WS-LINE (WS-I:1) TO WS-CH
               EVALUATE TRUE
                   WHEN WS-IN-QUOTES = "Y" AND WS-CH = X"22"
                       IF WS-I < WS-LINE-LEN AND WS-LINE (WS-I + 1:1) = X"22"
                           PERFORM ADD-CHAR
                           ADD 1 TO WS-I
                       ELSE
                           MOVE "N" TO WS-IN-QUOTES
                       END-IF
                   WHEN WS-IN-QUOTES = "Y"
                       PERFORM ADD-CHAR
                   WHEN WS-CH = X"22"
                       MOVE "Y" TO WS-IN-QUOTES
                   WHEN WS-CH = X"2C"
                       PERFORM NEW-CELL
                   WHEN OTHER
                       PERFORM ADD-CHAR
               END-EVALUATE
           END-PERFORM.
       NEW-CELL.
           IF WS-CELL-COUNT = 256
               MOVE "90" TO IS-STATUS
               MOVE "A line of the data source TICKETS's file has more than 256 values." TO IS-MESSAGE
           ELSE
               ADD 1 TO WS-CELL-COUNT
               MOVE SPACES TO WS-CELL-TEXT (WS-CELL-COUNT)
               MOVE 0 TO WS-CELL-LEN (WS-CELL-COUNT)
           END-IF.
       ADD-CHAR.
           ADD 1 TO WS-CELL-LEN (WS-CELL-COUNT)
           MOVE WS-CELL-LEN (WS-CELL-COUNT) TO WS-K
           IF WS-K > 1024
               PERFORM VALUE-TOO-LONG
           ELSE
               MOVE WS-CH TO WS-CELL-TEXT (WS-CELL-COUNT) (WS-K:1)
           END-IF.
       VALUE-TOO-LONG.
           MOVE "90" TO IS-STATUS
           MOVE "A value of the data source TICKETS is longer than the 1024 characters a data program reads." TO IS-MESSAGE.
      *> Whether the line passes every filter applied here, as the runner compares: exactly, trailing spaces ignored.
       MATCH-FILTERS.
           MOVE "Y" TO WS-MATCH
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > WS-FILTER-COUNT OR WS-MATCH = "N"
               MOVE WS-FILTER-POS (WS-V) TO WS-C
               MOVE "N" TO WS-HIT
               IF WS-C NOT > WS-CELL-COUNT
                   MOVE SPACES TO WS-VALUE
                   IF WS-CELL-LEN (WS-C) > 0
                       MOVE WS-CELL-LEN (WS-C) TO WS-K
                       MOVE WS-CELL-TEXT (WS-C) (1:WS-K) TO WS-VALUE
                   END-IF
                   PERFORM VARYING WS-N FROM 1 BY 1 UNTIL WS-N > WS-FILTER-N (WS-V) OR WS-HIT = "Y"
                       IF WS-VALUE = WS-FILTER-VALUE (WS-V WS-N)
                           MOVE "Y" TO WS-HIT
                       END-IF
                   END-PERFORM
               END-IF
               IF WS-HIT = "N"
                   MOVE "N" TO WS-MATCH
               END-IF
           END-PERFORM.
      *> The request's fields of the line: a missing value, or an empty one outside a text column, is NULL (\N).
       HAND-ROW.
           PERFORM CLEAR-ROW
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR WS-LONG = "Y"
               IF WS-F > 1
                   STRING X"09" DELIMITED BY SIZE
                       INTO WS-ROW WITH POINTER WS-ROW-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               END-IF
               MOVE WS-FIELD-POS (WS-F) TO WS-C
               MOVE 0 TO WS-VALUE-LEN
               IF WS-C NOT > WS-CELL-COUNT
                   MOVE WS-CELL-LEN (WS-C) TO WS-VALUE-LEN
               END-IF
               IF WS-C > WS-CELL-COUNT OR (WS-VALUE-LEN = 0 AND WS-FIELD-TEXT (WS-F) = "N")
                   STRING "\N" DELIMITED BY SIZE
                       INTO WS-ROW WITH POINTER WS-ROW-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               ELSE
                   IF WS-VALUE-LEN > 0
                       MOVE WS-CELL-TEXT (WS-C) (1:WS-VALUE-LEN) TO WS-VALUE
                       MOVE 0 TO WS-SPECIAL
                       INSPECT WS-VALUE (1:WS-VALUE-LEN) TALLYING WS-SPECIAL FOR ALL X"09" ALL X"0A" ALL X"0D" ALL "\"
                       IF WS-SPECIAL > 0
                           PERFORM ESCAPE-VALUE
                       ELSE
                           STRING WS-VALUE (1:WS-VALUE-LEN) DELIMITED BY SIZE
                               INTO WS-ROW WITH POINTER WS-ROW-PTR
                               ON OVERFLOW MOVE "Y" TO WS-LONG
                           END-STRING
                       END-IF
                   END-IF
               END-IF
           END-PERFORM
           PERFORM SEND-ROW.
       ESCAPE-VALUE.
           MOVE 1 TO WS-AT
           PERFORM UNTIL WS-AT > WS-VALUE-LEN OR WS-LONG = "Y"
               MOVE SPACE TO WS-DELIM
               MOVE 0 TO WS-PIECE-LEN
               UNSTRING WS-VALUE (1:WS-VALUE-LEN) DELIMITED BY X"09" OR X"0A" OR X"0D" OR "\"
                   INTO WS-PIECE DELIMITER IN WS-DELIM COUNT IN WS-PIECE-LEN
                   WITH POINTER WS-AT
               END-UNSTRING
               IF WS-PIECE-LEN > 0
                   STRING WS-PIECE (1:WS-PIECE-LEN) DELIMITED BY SIZE
                       INTO WS-ROW WITH POINTER WS-ROW-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               END-IF
               EVALUATE WS-DELIM
                   WHEN X"09"
                       STRING "\t" DELIMITED BY SIZE
                           INTO WS-ROW WITH POINTER WS-ROW-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
                   WHEN X"0A"
                       STRING "\n" DELIMITED BY SIZE
                           INTO WS-ROW WITH POINTER WS-ROW-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
                   WHEN X"0D"
                       STRING "\r" DELIMITED BY SIZE
                           INTO WS-ROW WITH POINTER WS-ROW-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
                   WHEN "\"
                       STRING "\\" DELIMITED BY SIZE
                           INTO WS-ROW WITH POINTER WS-ROW-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
               END-EVALUATE
           END-PERFORM.
       SEND-ROW.
           COMPUTE WS-ROW-USED = WS-ROW-PTR - 1
           IF WS-LONG = "Y"
               MOVE 131072 TO WS-ROW-USED
               MOVE "90" TO IS-STATUS
               MOVE "A row of the data source TICKETS is longer than the 131072 bytes a data program hands back; ask for fewer fields." TO IS-MESSAGE
           ELSE
               COBOL::"INSIGHT-ROW" ( IS-BATCH-HANDLE WS-ROW WS-ROW-STATUS )
               PERFORM ROW-SENT
           END-IF.
       ROW-SENT.
           IF WS-ROW-STATUS NOT = "00"
               MOVE "90" TO IS-STATUS
               MOVE "The Backend refused a row of the data source TICKETS: more rows than one call takes, or a handle that is not this call's." TO IS-MESSAGE
           ELSE
               ADD 1 TO WS-HANDED
           END-IF.
       CLEAR-ROW.
           IF WS-ROW-USED > 0
               MOVE SPACES TO WS-ROW (1:WS-ROW-USED)
           END-IF
           MOVE 1 TO WS-ROW-PTR.
      *> 90 in the source's words: the data source and the file status.
       FILE-FAILED.
           MOVE "90" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           STRING "The data source TICKETS could not be read (file status " DELIMITED BY SIZE
               WS-FS DELIMITED BY SIZE
               ")." DELIMITED BY SIZE
               INTO IS-MESSAGE
           END-STRING
           DISPLAY "DS-TICKETS: file status " WS-FS.
