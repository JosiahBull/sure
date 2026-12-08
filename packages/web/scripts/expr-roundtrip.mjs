// Unit check for the rule builder's emit/parse (`src/lib/rules/expr.ts`): asserts
// tree -> Zen -> tree round-trips and the exact seed expressions. Run: `pnpm test:expr`.
// Node loads the TypeScript module itself, by type stripping, so `expr.ts` must stay within
// what stripping accepts (no parameter properties or enums). This used to bundle it with
// esbuild out of the pnpm store, which stopped working once Vite no longer pulled esbuild in.
import path from "node:path";
import { pathToFileURL } from "node:url";

const E = await import(pathToFileURL(path.resolve("src/lib/rules/expr.ts")).href);

let fails = 0;
const eq = (a, b, msg) => {
  if (a !== b) {
    fails++;
    console.error(`FAIL ${msg}\n  expected: ${JSON.stringify(b)}\n  actual:   ${JSON.stringify(a)}`);
  } else console.log(`ok   ${msg}`);
};

const refs = {
  categories: [{ id: 3, name: "Groceries" }, { id: 7, name: "Dining" }],
  merchants: [{ id: 5, name: "Netflix" }],
  accounts: [{ id: 1, name: "Everyday" }, { id: 2, name: "Visa" }],
  accountKinds: ["bank", "credit_card"],
  currencies: ["NZD", "USD"],
};

// A tree -> Zen -> tree round-trip: the re-emitted Zen must be identical.
function roundtrip(build, label) {
  const zen = E.emit(build());
  const reparsed = E.parse(zen);
  const zen2 = reparsed ? E.emit(reparsed) : "<null>";
  eq(zen2, zen, `roundtrip: ${label}  (${zen})`);
}

const C = (field, op, values = []) => ({ kind: "condition", id: E.uid(), field, op, values });
const G = (combinator, children) => ({ kind: "group", id: E.uid(), combinator, children });

// Seed rule 1 (exact string the seeder writes).
const seed1 =
  "is_expense and (contains(lower(description), 'countdown') or contains(lower(description), 'new world') or contains(lower(description), \"pak'nsave\"))";
const p1 = E.parse(seed1);
eq(E.emit(p1), seed1, "seed 1 parses & re-emits identically");
eq(E.humanize(p1, refs), "Expense and Description contains countdown, new world, pak'nsave", "seed 1 humanizes");

// Seed rule 2.
const seed2 = "contains(lower(description), 'netflix')";
eq(E.emit(E.parse(seed2)), seed2, "seed 2 parses & re-emits identically");

// Emit shapes.
eq(E.emit(G("and", [C("amount", "gt", ["100"])])), "abs_amount > 100", "money gt");
eq(E.emit(G("and", [C("amount", "between", ["10", "20"])])), "abs_amount in [10..20]", "money between");
eq(E.emit(G("and", [C("category", "any_of", ["3", "7"])])), "category_id in [3, 7]", "category any_of");
eq(E.emit(G("and", [C("category", "none_of", ["3"])])), "not (category_id in [3])", "category none_of");
eq(E.emit(G("and", [C("category", "is_set", [])])), "category_id != null", "category is_set");
eq(E.emit(G("and", [C("account_kind", "any_of", ["bank", "credit_card"])])), "account_kind in ['bank', 'credit_card']", "account_kind any_of");
eq(E.emit(G("and", [C("month", "any_of", ["12"])])), "month in [12]", "month any_of numeric");
eq(E.emit(G("and", [C("exclude_from_cashflow", "is_true", [])])), "exclude_from_cashflow", "bool is_true");
eq(E.emit(G("and", [C("exclude_from_cashflow", "is_false", [])])), "not exclude_from_cashflow", "bool is_false");
eq(E.emit(G("and", [C("description", "equals", ["Rent"])])), "lower(description) in ['rent']", "text equals lowercases");
eq(E.emit(G("and", [C("description", "not_equals", ["a", "b"])])), "not (lower(description) in ['a', 'b'])", "text not_equals");
eq(E.emit(G("and", [C("description", "empty", [])])), "description == ''", "text empty");
eq(E.emit(G("and", [C("merchant", "starts_with", ["Uber"])])), "startsWith(lower(merchant), 'uber')", "text starts_with");
eq(E.emit(G("and", [C("notes", "regex", ["^INV-[0-9]+"])])), "matches(notes, '^INV-[0-9]+')", "regex keeps case");

// Nested groups: A and (B or C).
const nested = G("and", [
  C("direction", "is_expense", []),
  G("or", [C("amount", "gt", ["500"]), C("account", "any_of", ["2"])]),
]);
eq(E.emit(nested), "is_expense and (abs_amount > 500 or account_id in [2])", "nested and(or)");

// Round-trips over a spread of shapes.
roundtrip(() => nested, "nested and(or)");
roundtrip(() => G("or", [C("amount", "between", ["0", "50"]), C("currency", "none_of", ["USD"])]), "or with between + none_of");
roundtrip(() => G("and", [C("description", "not_contains", ["fee"]), C("category", "not_set", [])]), "not_contains + not_set");
roundtrip(() => G("and", [C("description", "contains", ["a", "b", "c"])]), "multi contains collapses");
roundtrip(() => G("and", [C("month", "none_of", ["1", "2"]), C("year", "gte", ["2024"])]), "month none_of + year");

// The built-in source-category rules (migration 0058) open in the builder, unchanged.
const builtIn = "category_id == null and lower(external_data.category) in ['bakeries', 'cafes and restaurants']";
const pb = E.parse(builtIn);
eq(E.emit(pb), builtIn, "built-in source rule parses & re-emits identically");
eq(E.humanize(pb, refs), "Category is not set and Source category is any of bakeries, cafes and restaurants", "built-in source rule humanizes");
roundtrip(() => G("or", [C("source_type", "equals", ["EFTPOS"]), C("source_merchant", "contains", ["hair", "barber"])]), "source fields");
eq(E.emit(G("and", [C("source_group", "empty", [])])), "external_data.group == ''", "source field empty");
eq(E.parse("abs_amount in [1..2]") !== null, true, "a range is still not a member path");

// Unparseable expressions fall back to null.
eq(E.parse("some_unknown_fn(x) > 3"), null, "unknown → null");
eq(E.parse("amount < -100"), null, "signed amount (not a builder field) → null");
eq(E.parse("this is not (valid"), null, "garbage → null");

console.log(fails === 0 ? "\nALL PASS" : `\n${fails} FAILED`);
process.exit(fails === 0 ? 0 : 1);
