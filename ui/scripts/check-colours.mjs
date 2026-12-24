// No colour literal in ui/src outside src/styles/tokens.css: everything else uses its variables, or a
// group's colour, which comes with the budget. Part of `npm run lint`.
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const NAMED = `aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue
blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan
darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen
darkorange darkorchid darkred darksalmon darkseagreen darkslateblue darkslategray darkslategrey
darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey dodgerblue firebrick floralwhite
forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey honeydew hotpink
indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral
lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen
lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen magenta
maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue
mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream mistyrose moccasin
navajowhite navy oldlace olive olivedrab orange orangered orchid palegoldenrod palegreen
paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple rebeccapurple red
rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue
slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white
whitesmoke yellow yellowgreen`.split(/\s+/);

const HEX = /#(?:[0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3,4})(?![\w-])/gi;
const FUNCTION = /(?<![\w-])(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(/gi;
/* A name counts only on its own: `--line-red` and `white-space` are not colours. */
const NAME = new RegExp(`(?<![\\w-])(?:${NAMED.join("|")})(?![\\w-])`, "gi");

/* Blanks comments, keeping the line numbers. Strings are skipped over, not blanked. */
function withoutComments(source, lineComments) {
  const token = lineComments
    ? /("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|`(?:\\.|[^`\\])*`)|\/\*[\s\S]*?\*\/|\/\/[^\n]*/g
    : /("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*')|\/\*[\s\S]*?\*\//g;
  return source.replace(token, (all, string) => string ?? all.replace(/[^\n]/g, " "));
}

/* Where a named colour could be meant: a CSS value, or a colour property or attribute in code. */
const CSS_VALUE = /(?<=:)[^;{}]*(?=[;}])/g;
const CODE_VALUE =
  /\b(?:color|background\w*|border\w*|outline\w*|fill|stroke|stopColor|floodColor|boxShadow|textShadow|caretColor|accentColor)\s*[:=]\s*\{?\s*(?:"[^"\n]*"|'[^'\n]*'|`[^`]*`)/g;

/** The colour literals of one file, as `{ line, literal }`. */
export function colourLiterals(file, source) {
  const css = file.endsWith(".css");
  const code = withoutComments(source, !css);
  const found = [];
  const add = (index, literal) => {
    found.push({ index, line: code.slice(0, index).split("\n").length, literal });
  };
  for (const pattern of [HEX, FUNCTION]) {
    for (const match of code.matchAll(pattern)) add(match.index, match[0]);
  }
  for (const value of code.matchAll(css ? CSS_VALUE : CODE_VALUE)) {
    for (const match of value[0].matchAll(NAME)) add(value.index + match.index, match[0]);
  }
  return found.sort((a, b) => a.index - b.index).map(({ line, literal }) => ({ line, literal }));
}

const TOKENS = join("styles", "tokens.css");

export function checkDirectory(root) {
  return readdirSync(root, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && /\.(?:[cm]?[jt]sx?|css|svg|html)$/.test(entry.name))
    .map((entry) => join(entry.parentPath, entry.name))
    .filter((path) => relative(root, path) !== TOKENS)
    .flatMap((path) =>
      colourLiterals(path, readFileSync(path, "utf8")).map((found) => ({
        file: relative(root, path),
        ...found,
      })),
    );
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const found = checkDirectory(fileURLToPath(new URL("../src", import.meta.url)));
  for (const { file, line, literal } of found) {
    console.error(`src/${file}:${line}: colour literal ${literal}; use a variable of tokens.css`);
  }
  if (found.length > 0) process.exit(1);
}
