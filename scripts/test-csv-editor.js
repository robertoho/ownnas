// Run: node scripts/test-csv-editor.js
// The web CSV editor's reading and writing (web/app.js): the separator a file uses, and a file
// opened and saved unchanged comes out byte for byte as it was.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

const source = fs.readFileSync(require('node:path').join(__dirname, '../web/app.js'), 'utf8');
function slice(name) {
  const start = source.indexOf(`function ${name}(`);
  assert.ok(start >= 0, `${name} is in app.js`);
  const end = source.indexOf('\n}\n', start);
  return source.slice(start, end + 3);
}
const names = ['tableSeparator', 'parseCsv', 'serializeCsv', 'mountTextEditor'];
for (const helper of ['readCsvRows', 'csvShape']) if (source.includes(`function ${helper}(`)) names.push(helper);
const context = { state: {}, textFormat: () => 'table', paintTextEditor() {} };
vm.createContext(context);
vm.runInContext(names.map(slice).join('\n') + '\nthis.csv = { tableSeparator, parseCsv, serializeCsv, mountTextEditor, csvShape: typeof csvShape === "function" ? csvShape : undefined };', context);
const { tableSeparator, parseCsv, serializeCsv, mountTextEditor, csvShape } = context.csv;

/** What the editor shows, then what it saves when nothing was changed. */
function open(name, text) {
  mountTextEditor(null, { path: name, name }, { content: text });
  const ed = context.state.editor;
  const rows = JSON.parse(JSON.stringify(parseCsv(text, ed.sep))); // arrays of this realm
  return { ed, rows, saved: serializeCsv(rows, ed.sep, ed.shape) };
}

// Semicolons (Excel where the comma is the decimal mark) are found, as the agent tools find them.
let { ed, rows, saved } = open('prices.csv', 'name;price\r\nTea;2,50\r\nCake;3,10\r\n');
assert.equal(ed.sep, ';');
assert.deepEqual(rows, [['name', 'price'], ['Tea', '2,50'], ['Cake', '3,10']]);
assert.equal(saved, 'name;price\r\nTea;2,50\r\nCake;3,10\r\n', 'CRLF and the final line break are kept');
assert.equal(tableSeparator('plain.csv', 'a,b;c\n1,2\n'), ',');
assert.equal(tableSeparator('quoted.csv', '"a;b",c,d\n'), ',', 'separators inside quotes do not count');
assert.equal(tableSeparator('data.tsv', 'a;b;c'), '\t');

// Rows of different widths stay as they were; no final line break stays without one.
({ rows, saved } = open('ragged.csv', 'a,b,c\n1\n2,3'));
assert.deepEqual(rows, [['a', 'b', 'c'], ['1', '', ''], ['2', '3', '']], 'the grid is padded for editing');
assert.equal(saved, 'a,b,c\n1\n2,3');

// A byte order mark stays, and quoted cells that need quotes keep them.
({ saved } = open('bom.csv', '\uFEFFname,note\n"Smith, J","said ""hi"""\n'));
assert.equal(saved, '\uFEFFname,note\n"Smith, J","said ""hi"""\n');

// Edits still come out right: a changed cell, and a column added (every row as wide again).
({ ed, rows } = open('edit.csv', 'a;b\r\n1\r\n'));
rows[1][1] = '2';
assert.equal(serializeCsv(rows, ed.sep, ed.shape), 'a;b\r\n1;2\r\n');
rows = rows.map(row => row.concat(['']));
rows[0][2] = 'c';
assert.equal(serializeCsv(rows, ed.sep, ed.shape), 'a;b;c\r\n1;2;\r\n');
assert.equal(serializeCsv([['x', '']], ','), 'x,', 'without a shape, as before');
// Cells quoted without needing it keep their quotes; only an edited cell is written again.
({ ed, rows, saved } = open('quoted.csv', '"id","name"\r\n"1","Ann"\r\n2,"B ""Bo"" C"\r\n'));
assert.equal(saved, '"id","name"\r\n"1","Ann"\r\n2,"B ""Bo"" C"\r\n');
rows[1][1] = 'Anna';
assert.equal(serializeCsv(rows, ed.sep, ed.shape), '"id","name"\r\n"1",Anna\r\n2,"B ""Bo"" C"\r\n');
assert.ok(csvShape, 'csvShape is defined');

console.log('CSV editor tests passed.');
