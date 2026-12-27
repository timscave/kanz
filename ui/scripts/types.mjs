// The types of the API, made from `docs/openapi.json`, which the server's registry writes.
//
//   node scripts/types.mjs          writes src/api/generated.ts
//   node scripts/types.mjs --check  fails when it is out of date
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const at = (path) => fileURLToPath(new URL(path, import.meta.url));
const FILE = at("../src/api/generated.ts");
const { paths, components } = JSON.parse(readFileSync(at("../../docs/openapi.json"), "utf8"));

/** The store fills these in, and no screen writes them. */
const ENVELOPE = ["dry_run", "idempotency_key", "reason", "based_on", "patch"];
const METHODS = ["get", "post", "put", "patch", "delete"];

const nameOf = (ref) => ref.split("/").pop();
const words = (text, indent = "") =>
  text ? `${indent}/** ${text.replaceAll("\n", " ").replaceAll("*/", "* /")} */\n` : "";

const grouped = (type) => (/[|&]|^readonly/.test(type) ? `(${type})` : type);

function typeOf(schema) {
  if (typeof schema !== "object") return "unknown";
  if (schema.$ref) return nameOf(schema.$ref);
  if (schema.const !== undefined) return JSON.stringify(schema.const);
  if (schema.enum) return schema.enum.map((one) => JSON.stringify(one)).join(" | ");
  const several = schema.anyOf ?? schema.oneOf;
  if (several) return [...new Set(several.map(typeOf))].join(" | ");
  if (schema.allOf) return schema.allOf.map(typeOf).join(" & ");
  if (Array.isArray(schema.type)) {
    return schema.type.map((type) => typeOf({ ...schema, type })).join(" | ");
  }
  switch (schema.type) {
    case "string":
    case "boolean":
    case "null":
      return schema.type;
    case "integer":
    case "number":
      return "number";
    case "array":
      return `readonly ${grouped(typeOf(schema.items ?? true))}[]`;
    case "object":
      return `{ ${fieldsOf(schema)
        .map((line) => line.trim())
        .join(" ")} }`;
    default:
      return "unknown";
  }
}

const fieldsOf = ({ properties = {}, required = [] }) =>
  Object.entries(properties).map(([name, field]) => {
    const mark = required.includes(name) ? "" : "?";
    return `${words(field.description, "  ")}  readonly ${name}${mark}: ${typeOf(field)};`;
  });

const operations = Object.entries(paths)
  .flatMap(([path, methods]) =>
    METHODS.filter((method) => methods[method]).map((method) => {
      const one = methods[method];
      const answer = one.responses["200"].content["application/json"].schema;
      return {
        name: one.operationId,
        method: method.toUpperCase(),
        path,
        // `/v1/admin` is about the file and who may connect: the export, the checks, the backups.
        owner: path.startsWith("/v1/admin/"),
        // `/v1/sync` is about the main server that this machine follows.
        syncs: path === "/v1/sync" || path.startsWith("/v1/sync/"),
        reads: one["x-kind"] === "read",
        input: typeOf(one["x-input"]),
        result: typeOf(answer),
      };
    }),
  )
  .sort((a, b) => (a.name < b.name ? -1 : 1));

const ofBudget = operations.filter((one) => !one.owner && !one.syncs);
const written = new Set(ofBudget.filter((one) => !one.reads).map((one) => one.input));

function declare([name, schema]) {
  const about = words(schema.description);
  if (schema.type !== "object" || !schema.properties) {
    const empty = schema.type === "object";
    return `${about}export type ${name} = ${empty ? "Readonly<Record<string, never>>" : typeOf(schema)};\n`;
  }
  const properties = Object.fromEntries(
    Object.entries(schema.properties).filter(
      ([field]) => !(written.has(name) && ENVELOPE.includes(field)),
    ),
  );
  const fields = fieldsOf({ ...schema, properties });
  return fields.length === 0
    ? `${about}export type ${name} = Readonly<Record<string, never>>;\n`
    : `${about}export interface ${name} {\n${fields.join("\n")}\n}\n`;
}

const text = `// Made by \`npm run types\` from docs/openapi.json. Do not edit it.

${Object.entries(components.schemas).map(declare).join("\n")}
/** Every read: what it is asked and what it answers. */
export interface Reads {
${ofBudget
  .filter((one) => one.reads)
  .map((one) => `  ${one.name}: { input: ${one.input}; result: ${one.result} };`)
  .join("\n")}
}

/** Every write and what it is asked. All of them answer with a \`WriteResult\`. */
export interface Writes {
${ofBudget
  .filter((one) => !one.reads)
  .map((one) => `  ${one.name}: ${one.input};`)
  .join("\n")}
}

/** What is about the file and the connected apps. None of it is in History. */
export interface Admin {
${operations
  .filter((one) => one.owner)
  .map((one) => `  ${one.name}: { input: ${one.input}; result: ${one.result} };`)
  .join("\n")}
}

/** What is about the main server that this machine follows. None of it is in History. */
export interface Syncs {
${operations
  .filter((one) => one.syncs)
  .map((one) => `  ${one.name}: { input: ${one.input}; result: ${one.result} };`)
  .join("\n")}
}

/** Where each operation is. A part in braces is a field of its input. */
export const ROUTES: Readonly<
  Record<
    keyof Reads | keyof Writes | keyof Admin | keyof Syncs,
    { readonly method: string; readonly path: string }
  >
> = {
${operations.map((one) => `  ${one.name}: { method: "${one.method}", path: "${one.path}" },`).join("\n")}
};
`;

if (!process.argv.includes("--check")) {
  writeFileSync(FILE, text);
} else if (readFileSync(FILE, "utf8") !== text) {
  console.error("src/api/generated.ts is not what docs/openapi.json says: run npm run types");
  process.exit(1);
}
