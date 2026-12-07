// mdBook's highlight.js (10.1.1) has no protobuf grammar, so this registers one, after highlight.js's
// own protobuf language (BSD-3-Clause):
// https://github.com/highlightjs/highlight.js/blob/main/src/languages/protobuf.js
// Option values are written in text format, where words such as `message` and `string` are keys,
// so a word followed by `:` is never a keyword or type. Neither is a word after `.`, a field path.
hljs.registerLanguage("protobuf", function (hljs) {
  const word = (words) => new RegExp("(?<!\\.)\\b(?:" + words.split(" ").join("|") + ")\\b(?!\\s*:)");
  return {
    name: "Protocol Buffers",
    aliases: ["proto"],
    contains: [
      hljs.QUOTE_STRING_MODE,
      hljs.APOS_STRING_MODE,
      hljs.C_LINE_COMMENT_MODE,
      hljs.C_BLOCK_COMMENT_MODE,
      {
        className: "title",
        begin: /(?<=\b(?:message|enum|service|rpc)\s+)[A-Za-z_]\w*/,
      },
      {
        className: "keyword",
        begin: word(
          "syntax edition package import option optional required repeated oneof map reserved extensions to max extend service rpc returns stream message enum",
        ),
      },
      {
        className: "type",
        begin: word("double float int32 int64 uint32 uint64 sint32 sint64 fixed32 fixed64 sfixed32 sfixed64 bool string bytes"),
      },
      { className: "literal", begin: word("true false") },
      hljs.NUMBER_MODE,
    ],
  };
});

// book.js highlights the page before this script loads, so protobuf blocks are redone.
document.querySelectorAll("code.language-protobuf").forEach((block) => hljs.highlightBlock(block));
