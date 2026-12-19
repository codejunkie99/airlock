const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const html = fs.readFileSync(path.join(__dirname, "../src/ui.html"), "utf8");
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];
new vm.Script(script);

// Run the real dashboard renderer with a small DOM stand-in.
const elements = new Map();
for (const match of html.matchAll(/\bid="([^"]+)"/g)) {
    elements.set(match[1], { style: {} });
}
const context = {
    document: {
        getElementById: id => elements.get(id),
    },
    localStorage: { getItem: () => null },
};
const source = script.split("  // Init")[0] + "\n  globalThis.render = renderHero; globalThis.estimate = calcEstimates;\n})();";
vm.runInNewContext(source, context);

const totals = {
    events: 1000,
    savings_events: 700,
    bytes_saved: 400000,
    turns_avoided: 10000,
    est_tokens_saved: 100000,
    est_usd_saved: 0.42,
};
context.render({ totals });
assert.equal(elements.get("heroMoney").textContent, "~$0.42");
assert.equal(elements.get("heroMoneyPrefix").textContent, "~100K tok · ");
assert.match(elements.get("savingsBasis").textContent, /700 of 1,000 events/);

const noSavings = context.estimate({ ...totals, est_tokens_saved: 0, est_usd_saved: 0 });
assert.equal(noSavings.tokens, 0);
assert.equal(noSavings.moneyUsd, 0);
console.log("Dashboard uses the engine's direct estimates and displays history coverage.");
