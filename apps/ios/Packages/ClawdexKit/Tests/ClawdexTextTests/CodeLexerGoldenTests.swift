import ClawdexText
import Testing

/// Under every line of code stands a line with one letter for each character:
/// `k` keyword, `t` type, `f` function, `s` string, `n` number, `c` comment, `.` punctuation, blank for plain text and white space.
struct CodeLexerGoldenTests {
    struct Golden: Sendable, CustomTestStringConvertible {
        let language: String
        let lines: [(code: String, kinds: String)]
        var code: String { lines.map(\.code).joined(separator: "\n") }
        var testDescription: String { language }

        init(_ language: String, _ text: String) {
            self.language = language
            let all = text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
            lines = stride(from: 0, to: all.count - 1, by: 2).map { (all[$0], all[$0 + 1]) }
        }
    }

    @Test(arguments: goldens) func colours(golden: Golden) {
        let letters: [TokenKind: Character] = [
            .keyword: "k", .type: "t", .function: "f", .string: "s", .number: "n", .comment: "c", .punctuation: ".", .plain: " ",
        ]
        let marks = CodeLexer.tokens(golden.code, language: golden.language).map { token in
            String(token.text.map { $0.isWhitespace ? $0 : letters[token.kind] ?? "?" })
        }.joined().split(separator: "\n", omittingEmptySubsequences: false)
        #expect(marks.count == golden.lines.count)
        for (line, var kinds) in zip(golden.lines, marks) {
            while kinds.last?.isWhitespace == true { kinds.removeLast() }
            #expect(kinds == line.kinds, "\(line.code)")
        }
    }

    static let goldens = [
        Golden("swift", #"""
            /// A shop. Don't panic.
            ccc c ccccc ccccc cccccc
            @Observable final class Store: Sendable {
            kkkkkkkkkkk kkkkk kkkkk ttttt. tttttttt .
                private var items: [String: Int] = [:] // count
                kkkkkkk kkk      . .tttttt. ttt. . ... cc ccccc
                static let limit = 0x1F + 1_000 - 2.5e-3
                kkkkkk kkk       . nnnn . nnnnn . nnnnnn


                func add<T: Hashable>(_ name: T, for list: [T]) async throws -> Bool {
                kkkk fff.t. tttttttt..      . t. kkk     . .t.. kkkkk kkkkkk .. tttt .
                    guard items.count < 10, name != nil else { return false }
                    kkkkk      .      . nn.      .. kkk kkkk . kkkkkk kkkkk .
                    let text = "Hi \(name), \(list.map { "\($0)" }.joined())!"
                    kkk      . sss ..    .s ..    .    . s..  .s ..ffffff...ss
                    let raw = #"a "quoted" \"# + name
                    kkk     . sss ssssssss sss .
                    print("""
                    fffff.sss
                        Total: \(items.count)
                        ssssss ..     .     .
                        "don't"
                        sssssss
                        """)
                        sss.
                    /* a block
                    cc c ccccc
                       comment */
                       ccccccc cc
                    #if DEBUG
                    kkk
                    dump(items[raw], for: .default)
                    ffff.     .   ..    . .       .
                    #endif
                    kkkkkk
                    switch raw {
                    kkkkkk     .
                    default: break
                    kkkkkkk. kkkkk
                    }
                    .
                    return try await save(text)
                    kkkkkk kkk kkkkk ffff.    .
                }
                .
            }
            .
            """#),
        Golden("tsx", #"""
            import { useState } from "react";
            kkkkkk .          . kkkk sssssss.
            type Props = { name: string; onDone?: () => void };
            kkkk ttttt . .     . tttttt.       .. .. .. kkkk ..


            // Don't panic.
            cc ccccc cccccc
            export function Greeting({ name }: Props) {
            kkkkkk kkkkkkkk ffffffff..      .. ttttt. .
              const [open, setOpen] = useState<boolean>(false);
              kkkkk .    .        . .         .ttttttt..kkkkk..
              const label = `Hi ${name.replace(/[/"'`]/g, "")}, ${open ? `it's ${1 + 1}` : "bye"}!`;
              kkkkk       . sss ..    .fffffff.sssssssss. ss..s ..     . sssss ..n . n.s . sssss.ss.
              const half = name!.length! / 2;
              kkkkk      .     ..      . . n.
              if (open && half < 3) return <Text>None</Text>;
              kk .     ..      . n. kkkkkk .tttt.    ..tttt..
              return (
              kkkkkk .
                <View // the frame
                .tttt cc ccc ccccc
                  style={{ flex: 1 }} onPress={() => setOpen(!open)}>
                  fffff...     . n .. fffffff.... .. fffffff..    ...
                  <h1 className="big">Hello,<br /> {name}! Don't panic.</h1>
                  .kk fffffffff.sssss.      .kk .. .    .              ..kk.
                  {open && <Details id={(4 + 2) / 3} type="a" />}
                  .     .. .ttttttt ff...n . n. . n. ffff.sss ...
                  {/* a comment */}
                  .cc c ccccccc cc.
                  <></>
                  .....
                </View>
                ..tttt.
              );
              ..
            }
            .
            const first = <T,>(list: T[]): T | undefined => [...new Set(list)][0];
            kkkkk       . .t...    . t.... t . kkkkkkkkk .. ....kkk ttt.    ...n..
            const Box = styled.div`color: red`;
            kkkkk ttt .       .   sssssss ssss.
            const copy = <Item extends object>(item: Item) => ({ ...item });
            kkkkk      . .tttt kkkkkkk tttttt..    . tttt. .. .. ...     ...
            """#),
        Golden("javascript", #"""
            #!/usr/bin/env node
            cccccccccccccc cccc
            const type = require("fs").readFileSync;
            kkkkk      . fffffff.ssss..            .
            module.exports = { class: 1, run: () => type(`a${1}`) };
                  .        . .      . n.    . .. .. ffff.ss..n.s. ..
            """#),
        Golden("python", #"""
            #!/usr/bin/env python3
            cccccccccccccc ccccccc
            """Module docs. It's long.
            sssssssss sssss ssss sssss


            Second line."""
            ssssss ssssssss
            from dataclasses import dataclass
            kkkk             kkkkkk


            @dataclass(frozen=True)
            kkkkkkkkkk.      .kkkk.
            class Point(Base):
            kkkkk ttttt.tttt..
                name: str | None = None  # don't
                    . ttt . kkkk . kkkk  c ccccc


                def norm(self, *, scale=1.5e3) -> float:
                kkk ffff.kkkk. ..      .nnnnn. .. ttttt.
                    if not self.name:
                    kk kkk kkkk.    .
                        raise ValueError(f"bad {self.name!r}")
                        kkkkk tttttttttt.sssss ssssssssssssss.
                    return sum(v ** 2 for v in [1, 0xFF]) / 2
                    kkkkkk fff.  .. n kkk   kk .n. nnnn.. . n


            print(r"\d+\"", b'raw', len(sys.argv))
            fffff.ssssssss. ssssss. fff.   .    ..
            """#),
        Golden("rust", #"""
            /// A parser that borrows. Don't copy.
            ccc c cccccc cccc cccccccc ccccc ccccc
            #[derive(Debug, Clone)]
            ..ffffff.ttttt. ttttt..
            pub struct Parser<'a> {
            kkk kkkkkk tttttt.tt. .
                text: &'a str,
                    . .tt ttt.
            }
            .


            impl<'a> Parser<'a> {
            kkkk.tt. tttttt.tt. .
                pub fn next(&mut self) -> Option<char> {
                kkk kk ffff..kkk kkkk. .. tttttt.tttt. .
                    let c = self.text.chars().next()?;
                    kkk   . kkkk.    .fffff...ffff....
                    match c {
                    kkkkk   .
                        '\'' | '"' => println!("quote {c}"),
                        ssss . sss .. fffffff..ssssss ssss..
                        'a'..='z' | 'é' => self.at += 1_u64 as usize,
                        sss...sss . sss .. kkkk.   .. nnnnn kk ttttt.
                        _ => return None,
                          .. kkkkkk tttt.
                    }
                    .
                    let json = r#"{"key": "it's"}"#;
                    kkk      . ssssssssss sssssssss.
                    let list = vec![1, 2].iter().collect::<Vec<_>>();
                    kkk      . fff..n. n..ffff...       ...ttt. .....
                    let part = (&list[0..2], pair.1, .5);
                    kkk      . ..    .n..n..     .n. nn..
                    Some(c)
                    tttt. .
                }
                .
            }
            .
            """#),
        Golden("go", #"""
            package main
            kkkkkkk


            import "net/http"
            kkkkkk ssssssssss


            // Server answers requests. Don't copy it.
            cc cccccc ccccccc ccccccccc ccccc cccc ccc
            type Server struct {
            kkkk        kkkkkk .
                Port int `json:"port"`
                     ttt sssssssssssss
            }
            .


            func (s *Server) Start(ctx context.Context) error {
            kkkk .  .      . fffff.           .       . ttttt .
                mux := http.NewServeMux()
                    ..     .fffffffffff..
                for i := 0; i < 10; i++ {
                kkk   .. n.   . nn.  .. .
                    go worker(i, make(chan string), 'a')
                    kk ffffff. . ffff.kkkk tttttt.. sss.
                }
                .
                fmt.Printf("port %d\n", s.Port)
                   .ffffff.sssss sssss.  .    .
                return nil
                kkkkkk kkk
            }
            .
            """#),
        Golden("json", #"""
            {
            .
              "name": "clawdex",
              tttttt. sssssssss.
              "count": -12.5e3,
              ttttttt. .nnnnnn.
              "ok": true,
              tttt. kkkk.
              "none": null,
              tttttt. kkkk.
              "list": ["a", "b\"c", 3],
              tttttt. .sss. ssssss. n..
              "nested": { "a:b": {} }
              tttttttt. . ttttt. .. .
            }
            .
            """#),
        Golden("bash", #"""
            #!/usr/bin/env bash
            cccccccccccccc cccc
            set -euo pipefail
            fff
            NAME="World" # don't
            tttt.sssssss c ccccc
            export NODE_ENV=production
            ffffff tttttttt.
            if [ -z "${1:-}" ]; then
            kk .    ssssssss .. kkkk
              echo "Usage: $0 <file>" >&2
              ffff sssssss ss sssssss ..n
            fi
            kk
            for file in *.txt; do grep -n 'TODO' "$file" | wc -l; done
            kkk      kk      . kk ffff    ssssss sssssss . ff   . kkkk
            npm install --save-dev typescript@5.4 && npm run build
            fff                                   .. fff
            mkdir -p src/{app,lib} && wc -w <<< "$NAME"
            fffff        .       . .. ff    ... sssssss
            case "$1" in
            kkkk ssss kk
              -h|--help) usage ;;
                .      .       ..
            esac
            kkkk
            git commit -m "$(cat <<-'EOF'
            fff           s..fff ssssssss
            fix: don't crash
            ssss sssss sssss
            EOF
            sss
            )"
            .s
            cd "$(dirname "$0")/.." && echo $((1 << count)) > "$HOME/out.txt"
            ff s..fffffff ssss.ssss .. ffff ...n ..      .. . sssssssssssssss
            build() {
            fffff.. .
              ./scripts/build.sh --port=3000 ${NAME:-x} \
              ffffffffffffffffff       .nnnn tttttttttt .
                it\'s
                  ..
            }
            .
            $ npm start
            . fff
            """#),
        Golden("yaml", #"""
            # Runs on every push
            c cccc cc ccccc cccc
            name: Don't stop
            tttt
            on:
            tt
              push:
              tttt
                branches: [main, "release/*"]
                tttttttt         sssssssssss
            env:
            ttt
              NODE_VERSION: 20
              tttttttttttt  nn
              DEBUG: true # don't ship
              ttttt  kkkk c ccccc cccc
              URL: https://example.com/#top
              ttt
            jobs:
            tttt
              build:
              ttttt
                runs-on: ubuntu-24.04
                ttttttt
                steps:
                ttttt
                  - uses: actions/checkout@v4
                    tttt
                  - run: |
                    ttt
                      npm ci

            """#),
        Golden("sql", #"""
            -- Who isn't active?
            cc ccc ccccc ccccccc
            SELECT u.id, COUNT(*) AS total /* per user */
            kkkkkk  .  . fffff... kk       cc ccc cccc cc
            FROM users u
            kkkk
            left join orders o on o.user_id = u.id and o.state <> 'it''s open'
            kkkk kkkk          kk  .        .  .   kkk  .      .. ssssss sssss
            WHERE u.created_at > now() - interval '30 days'
            kkkkk  .           . fff.. . tttttttt sss sssss
            GROUP BY u.id LIMIT 5;
            kkkkk kk  .   kkkkk n.
            CREATE TABLE notes (
            kkkkkk kkkkk       .
              id bigserial PRIMARY KEY,
                 ttttttttt kkkkkkk kkk.
              "order" varchar(20) NOT NULL DEFAULT ''
              sssssss ttttttt.nn. kkk kkkk kkkkkkk ss
            );
            ..
            """#),
        Golden("html", #"""
            <!DOCTYPE html>
            ..kkkkkkk ffff.
            <html lang="en">
            .kkkk ffff.ssss.
            <!-- don't cache -->
            cccc ccccc ccccc ccc
            <style>
            .kkkkk.
              .card { color: #1a2b3c; }
              fffff . ttttt. nnnnnnn. .
            </style>
            ..kkkkk.
            <script type="module">
            .kkkkkk ffff.ssssssss.
              const list = document.querySelectorAll("li"); // don't
              kkkkk      .         .ffffffffffffffff.ssss.. cc ccccc
            </script>
            ..kkkkkk.
            <body hidden class="main" tabindex=0 lang=en>
            .kkkk ffffff fffff.ssssss ffffffff.s ffff.ss.
              <p>Tom &amp; Jerry aren't <b>here</b> yet<!-- 1 --> 1 < 2</p>
              .k.                       .k.    ..k.    cccc c ccc      ..k.
              <img src='a.png' alt="" />
              .kkk fff.sssssss fff.ss ..
            </body>
            ..kkkk.
            </html>
            ..kkkk.
            """#),
        Golden("xml", #"""
            <?xml version="1.0" encoding="UTF-8"?>
            ..kkk fffffff.sssss ffffffff.sssssss..
            <dict>
            .kkkk.
              <key>CFBundleName</key> <true/>
              .kkk.            ..kkk. .kkkk..
            </dict>
            ..kkkk.
            """#),
        Golden("css", #"""
            /* Cards don't float */
            cc ccccc ccccc ccccc cc
            :root { --gap: 1.5rem; }
            .     . ttttt. nnnnnn. .
            @media (max-width: 600px) {
            kkkkkk .ttttttttt. nnnnn. .
              .card-title:hover > h1, #main {
              fffffffffff.      . kk. nnnnn .
                color: #1a2b3c;
                ttttt. nnnnnnn.
                margin: 0 auto -4px;
                tttttt. n      .nnn.
                background: url("img.png") no-repeat;
                tttttttttt. fff.sssssssss.          .
                width: calc(100% - var(--gap)) !important;
                ttttt. ffff.nnnn . fff.     .. .kkkkkkkkk.
              }
              .
            }
            .
            """#),
        Golden("diff", #"""
            diff --git a/src/a.ts b/src/a.ts

            --- a/src/a.ts
            fff ffffffffff
            +++ b/src/a.ts
            sss ssssssssss
            @@ -1,3 +1,4 @@ function f() {
            tt tttt tttt tt tttttttt ttt t
             const a = 1;

            -const b = "old";
            ffffff f f ffffff
            +const b = "new";
            ssssss s s ssssss
            +
            s
             return a;

            """#),
        Golden("toml", #"""
            # Don't edit
            c ccccc cccc
            [package]
            .       .
            name = "clawdex"
            tttt . sssssssss
            version.workspace = true
            ttttttttttttttttt . kkkk
            serde = { version = "1.0", features = ['derive'] }
            ttttt . . ttttttt . sssss. tttttttt . .ssssssss. .
            timeout = 1_000
            ttttttt . nnnnn
            """#),
        Golden("kotlin", #"""
            @Composable
            kkkkkkkkkkk
            fun Greeting(name: String, count: Int = 3) {
            kkk ffffffff.    . tttttt.      . ttt . n. .
                val text = "Hi ${name.trim()}, it's $count"
                kkk      . sss ..    .ffff...s ssss sssssss
                Text(text) // don't
                tttt.    . cc ccccc
            }
            .
            fun String.initials(): String = split(' ').joinToString("") { it.take(1) }
            kkk tttttt.ffffffff... tttttt . fffff.s s..ffffffffffff.ss. .   .ffff.n. .
            """#),
        Golden("java", #"""
            @Override
            kkkkkkkkk
            public static void main(String[] args) throws IOException {
            kkkkkk kkkkkk tttt ffff.tttttt..     . kkkkkk ttttttttttt .
                int count = 3; // don't
                ttt       . n. cc ccccc
                System.out.println("Hi " + args.length + 'c');
                tttttt.   .fffffff.sss s .     .       . sss..
            }
            .
            """#),
        Golden("c", #"""
            #include <stdio.h>
            kkkkkkkk .     . .
            /* Don't */
            cc ccccc cc
            int main(int argc, char *argv[]) {
            ttt ffff.ttt     . tttt .    ... .
                size_t size = 0xFF;
                tttttt      . nnnn.
                printf("%d\n", argc);
                ffffff.ssssss.     ..
                return MAX_SIZE - 'a';
                kkkkkk          . sss.
            }
            .
            """#),
        Golden("cpp", #"""
            template <typename T>
            kkkkkkkk .kkkkkkkk t.
            std::vector<int> sorted(const Names& names) {
               ..tttttt.ttt. ffffff.kkkkk ttttt.      . .
                auto big = 1'000'000; // don't
                kkkk     . nnnnnnnnn. cc ccccc
                NSLog(@"it's %s", R"({"a": "b"})");
                ttttt.ssssss sss. ssssssss ssssss..
                return nullptr;
                kkkkkk kkkkkkk.
            }
            .
            """#),
        Golden("ruby", #"""
            =begin
            cccccc
            Don't
            ccccc
            =end
            cccc
            class User < Record
            kkkkk tttt . tttttt
              KINDS = %w[it's here].freeze
                    . sssssss sssss.
              def self.find(name, if: nil)
              kkk kkkk.ffff.    .   . kkk.
                puts "Hi #{name.upcase}, it's" unless name =~ /["#]/ # don't
                     sss ..    .      .s sssss kkkkkk      .. ssssss c ccccc
              end
              kkk
            end
            kkk
            """#),
        Golden("unknown", #"""
            12 files changed, 3 insertions(+), don't worry
            nn                n
            src/app-2/index.ts   # the entry, isn't it
                                 c ccc cccccc ccccc cc
            see issue#12, "the docs" and https://example.com // here
                          ssss sssss                         cc cccc
            """#),
        // A string that is not closed ends with its line, a comment with the text.
        Golden("c", #"""
            char *open = "not closed;
            tttt .     . ssss sssssss
            int next = 1; /* nor is this
            ttt      . n. cc ccc cc cccc
            }
            c
            """#),
        // Lines of a diff can start inside an element, and hold the old and the new tag: the element ends at the bracket around it.
        Golden("tsx", #"""
                  hello there

                </View>
                ..tttt.
                <Text size={1}>
                .tttt ffff..n..
                <Text size={2}>
                .tttt ffff..n..
                  Don't

                </Text>
                ..tttt.
              }
              .
              const next = 1;
              kkkkk      . n.
            """#),
    ]
}
