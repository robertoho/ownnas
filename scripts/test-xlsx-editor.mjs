// Checks for the XLSX editor (web/xlsx-editor.js) in jsdom. Install jsdom as for the document editors,
// or set XLSX_TEST_DOM to another jsdom/lib/api.js.
import assert from 'node:assert/strict';
import { pathToFileURL } from 'node:url';
const { JSDOM } = await import(pathToFileURL(process.env.XLSX_TEST_DOM || '/tmp/ownnas-docx-test/node_modules/jsdom/lib/api.js'));
const dom = new JSDOM('<div id="editor"></div>', { pretendToBeVisual: true });
for (const key of ['window', 'document', 'DOMParser', 'XMLSerializer', 'Event', 'KeyboardEvent', 'Node', 'requestAnimationFrame', 'cancelAnimationFrame']) {
  globalThis[key] = key === 'window' ? dom.window : dom.window[key];
}
// jsdom has no layout or canvas: give the grid a viewport and let text measuring fall back.
Object.defineProperty(dom.window.HTMLElement.prototype, 'clientHeight', { get() { return 600; } });
Object.defineProperty(dom.window.HTMLElement.prototype, 'clientWidth', { get() { return 800; } });
dom.window.HTMLCanvasElement.prototype.getContext = () => null;
const { zipSync, unzipSync, strToU8, strFromU8 } = await import('../web/vendor/three/addons/libs/fflate.module.js');
const { addConditionalRule, conditionalFormats, conditionalRules, fillSeries, linkTarget, mountXlsxEditor, removeConditional, setValidation, sqrefText, structureBlocked, subtractArea, openXlsx, parseInput, readHtmlTable, restructure } = await import('../web/xlsx-editor.js');

const { parseRef } = await import('../web/sheet-formula.js');
const serializeNode = node => new XMLSerializer().serializeToString(node);
const NS = 'http://schemas.openxmlformats.org/spreadsheetml/2006/main';
const sheet = `<worksheet xmlns="${NS}"><dimension ref="A1:B3"/><sheetData>
<row r="1"><c r="A1"><v>10</v></c><c r="B1"><f t="shared" ref="B1:B2" si="0">A1*2</f><v>20</v></c></row>
<row r="2"><c r="A2"><v>20</v></c><c r="B2"><f t="shared" si="0"/><v>40</v></c></row>
<row r="3"><c r="A3" s="1"><f>SUM(A1:A2)</f><v>30</v></c><c r="B3" t="s"><v>0</v></c></row>
</sheetData><sheetProtection sheet="false"/></worksheet>`;
const files = {
  '[Content_Types].xml': `<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/xl/calcChain.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml"/></Types>`,
  'xl/workbook.xml': `<workbook xmlns="${NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>`,
  'xl/_rels/workbook.xml.rels': `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain" Target="calcChain.xml"/></Relationships>`,
  'xl/worksheets/sheet1.xml': sheet,
  'xl/sharedStrings.xml': `<sst xmlns="${NS}"><si><t>Note</t></si></sst>`,
  'xl/styles.xml': `<styleSheet xmlns="${NS}"><numFmts count="1"><numFmt numFmtId="164" formatCode="#,##0.00 &quot;€&quot;"/></numFmts><fonts count="1"><font><sz val="11"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="164" fontId="0" fillId="0" borderId="0" applyNumberFormat="1"/></cellXfs></styleSheet>`,
  'xl/calcChain.xml': `<calcChain xmlns="${NS}"><c r="A3" i="1"/></calcChain>`,
  'docProps/custom.xml': '<Properties/>',
};
const bytes = zipSync(Object.fromEntries(Object.entries(files).map(([name, text]) => [name, strToU8(text)])));

assert.deepEqual(parseInput('2026-03-15'), { kind: 'number', value: 46096, format: 'yyyy-mm-dd' });
assert.deepEqual(parseInput('12.5%'), { kind: 'number', value: 0.125, format: '0.00%' });
assert.deepEqual(parseInput('1.234,5', { decimal: ',' }), { kind: 'number', value: 1234.5 });
assert.deepEqual(parseInput("'007"), { kind: 'text', value: '007' });
assert.deepEqual(parseInput('=A1+1'), { kind: 'formula', value: 'A1+1' });

const container = document.getElementById('editor');
let saved = null;
const editor = mountXlsxEditor(container, bytes, { onSave: async data => { saved = data; } });
await new Promise(resolve => requestAnimationFrame(resolve));
const texts = () => [...container.querySelectorAll('.xlsx-cell')].map(cell => cell.textContent);
assert.ok(texts().includes('30.00 €'), 'number formats are applied');
assert.ok(texts().includes('Note'), 'shared strings are shown');
assert.match(container.querySelector('.xlsx-note').textContent, /^$/, 'sheet="false" protection is not protection');

// Type 15 into A1: Ctrl+Home, then a key starts editing and Enter commits.
const grid = container.querySelector('.xlsx-scroll');
grid.focus();
grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', ctrlKey: true, bubbles: true }));
grid.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true }));
const input = container.querySelector('.xlsx-cell-editor');
assert.equal(input.hidden, false);
input.value = '15';
input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
assert.equal(container.querySelector('.xlsx-address').textContent, 'A2', 'Enter moves down');
await new Promise(resolve => requestAnimationFrame(resolve));
assert.ok(texts().includes('35.00 €'), 'the total recalculates');
assert.ok(texts().includes('30'), 'the shared formula recalculates');
assert.equal(editor.dirty, true);

// Undo and redo.
grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true }));
await new Promise(resolve => requestAnimationFrame(resolve));
assert.ok(texts().includes('30.00 €'));
grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'y', ctrlKey: true, bubbles: true }));
await editor.save();
assert.equal(editor.dirty, false);

const out = unzipSync(saved);
assert.ok(!out['xl/calcChain.xml'], 'the stale calculation chain is dropped');
assert.ok(!strFromU8(out['xl/_rels/workbook.xml.rels']).includes('calcChain'));
assert.ok(!strFromU8(out['[Content_Types].xml']).includes('calcChain'));
assert.match(strFromU8(out['xl/workbook.xml']), /fullCalcOnLoad="1"/);
assert.equal(strFromU8(out['docProps/custom.xml']), '<Properties/>', 'other parts are kept');
const xml = new DOMParser().parseFromString(strFromU8(out['xl/worksheets/sheet1.xml']), 'application/xml');
const cell = ref => [...xml.getElementsByTagNameNS(NS, 'c')].find(c => c.getAttribute('r') === ref);
const value = ref => cell(ref).getElementsByTagNameNS(NS, 'v')[0]?.textContent;
assert.equal(value('A1'), '15');
assert.equal(value('A3'), '35', 'formula results are saved for apps that read cached values');
assert.equal(value('B1'), '30');
assert.equal(cell('B2').getElementsByTagNameNS(NS, 'f')[0].getAttribute('t'), 'shared', 'untouched shared formulas stay shared');
editor.destroy();

// Typing a formula: function suggestions, argument hints, and cells clicked or reached with arrows.
{
  const typing = mountXlsxEditor(container, bytes, {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const canvas = container.querySelector('.xlsx-canvas');
  const input = container.querySelector('.xlsx-cell-editor');
  const assist = container.querySelector('.xlsx-assist');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const type = text => { input.setRangeText(text, input.selectionStart, input.selectionEnd, 'end'); input.dispatchEvent(new Event('input', { bubbles: true })); };
  // Cell centres: row headers are 46 px wide, column headers 24 px high.
  const at = (type, col, row) => canvas.dispatchEvent(new window.MouseEvent(type, { button: 0, bubbles: true, cancelable: true, clientX: 46 + 64 * (col - 1) + 10, clientY: 24 + 20 * (row - 1) + 8 }));
  grid.focus();
  key(grid, 'Home', { ctrlKey: true });
  key(grid, 'ArrowRight'); key(grid, 'ArrowRight');
  key(grid, '=');
  type('su');
  const names = () => [...assist.querySelectorAll('.xlsx-assist-name')].map(item => item.textContent);
  assert.equal(assist.hidden, false, 'functions are suggested');
  assert.deepEqual(names(), ['SUM', 'SUMIF', 'SUMIFS', 'SUBSTITUTE', 'SUMPRODUCT'], 'shortest first');
  type('m');
  assert.deepEqual(names(), ['SUM', 'SUMIF', 'SUMIFS', 'SUMPRODUCT']);
  key(input, 'ArrowDown');
  assert.equal(assist.querySelector('[aria-selected="true"]').textContent.startsWith('SUMIF'), true, 'arrows choose');
  key(input, 'ArrowUp');
  key(input, 'Tab');
  assert.equal(input.value, '=SUM(', 'Tab puts the function in');
  assert.equal(container.querySelector('.xlsx-address').textContent, 'C1', 'and does not leave the cell');
  assert.match(assist.textContent, /^SUM\(number1, \[number2\], …\)/, 'its arguments are shown');
  assert.equal(assist.querySelector('b').textContent, 'number1');
  at('pointerdown', 1, 1);
  assert.equal(input.value, '=SUM(A1', 'a click puts the cell in');
  assert.equal(input.hidden, false, 'and keeps editing');
  at('pointermove', 1, 2);
  at('pointerup', 1, 2);
  assert.equal(input.value, '=SUM(A1:A2', 'dragging makes it a range');
  assert.equal(container.querySelector('.xlsx-point').hidden, false, 'the range pointed at is marked');
  type(',');
  assert.equal(assist.querySelector('b').textContent, '[number2]', 'the argument typed is the one shown');
  at('pointerdown', 2, 1);
  at('pointerup', 2, 1);
  at('pointerdown', 2, 2);
  at('pointerup', 2, 2);
  assert.equal(input.value, '=SUM(A1:A2,B2', 'clicking again replaces the cell just put in');
  type(')');
  at('pointerdown', 1, 3);
  assert.equal(input.hidden, true, 'a click where no reference can go ends the edit');
  at('pointerup', 1, 3);
  key(grid, 'ArrowUp'); key(grid, 'ArrowUp'); key(grid, 'ArrowRight'); key(grid, 'ArrowRight');
  assert.equal(container.querySelector('.xlsx-address').textContent, 'C1');
  assert.equal(container.querySelector('.xlsx-formula').value, '=SUM(A1:A2,B2)');

  key(grid, 'ArrowDown');
  key(grid, '=');
  key(input, 'ArrowLeft');
  assert.equal(input.value, '=B2', 'an arrow puts the cell beside in');
  key(input, 'ArrowUp');
  assert.equal(input.value, '=B1', 'and moves it');
  key(input, 'ArrowLeft', { shiftKey: true });
  assert.equal(input.value, '=A1:B1', 'Shift+arrow makes it a range');
  type('+1');
  key(input, 'ArrowUp');
  assert.equal(input.value, '=A1:B1+1', 'where no reference can go, arrows move in the text as before');
  typing.destroy();
}

// Filling: series go on, other things are copied.
{
  const run = (entries, ks) => { const series = fillSeries(entries); return series && ks.map(k => series(k)?.value); };
  const num = value => ({ kind: 'number', value }), text = value => ({ kind: 'text', value });
  assert.deepEqual(run([num(1), num(2)], [2, 3, -1]), [3, 4, 0], 'numbers count on, and back');
  assert.deepEqual(run([num(0.1), num(0.2)], [2]), [0.3], 'without floating-point dust');
  assert.equal(fillSeries([num(5)]), null, 'one number is copied');
  assert.deepEqual(run([{ kind: 'number', value: 46000, date: true }], [1, 2]), [46001, 46002], 'one date goes on a day at a time');
  assert.deepEqual(run([text('Item 1')], [1, 2]), ['Item 2', 'Item 3']);
  assert.deepEqual(run([text('Q01'), text('Q03')], [2]), ['Q05'], 'zeros in front are kept');
  assert.deepEqual(run([text('Mon')], [1, 6, 7]), ['Tue', 'Sun', 'Mon'], 'weekdays wrap');
  assert.deepEqual(run([text('JANUARY'), text('MARCH')], [2]), ['MAY'], 'months step, in the same case');
  assert.equal(fillSeries([text('a'), num(1)]), null, 'a mix is copied');
  assert.equal(fillSeries([text('x'), text('y')]), null);
}

// Inserting and deleting rows and columns moves cells, formulas everywhere, and merged cells.
{
  const two = { ...files,
    'xl/workbook.xml': `<workbook xmlns="${NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Other" sheetId="2" r:id="rId3"/></sheets><definedNames><definedName name="Total">Data!$A$3</definedName></definedNames></workbook>`,
    'xl/_rels/workbook.xml.rels': `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>`,
    'xl/worksheets/sheet1.xml': sheet.replace('</sheetData>', '<row r="5"><c r="A5"><v>1</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A5:B6"/></mergeCells><conditionalFormatting sqref="A1:A3"><cfRule type="expression" priority="1"><formula>A1&gt;15</formula></cfRule></conditionalFormatting>'),
    'xl/worksheets/sheet2.xml': `<worksheet xmlns="${NS}"><sheetData><row r="1"><c r="A1"><f>Data!A3+Data!B2</f><v>70</v></c></row></sheetData></worksheet>`,
  };
  const book = openXlsx(zipSync(Object.fromEntries(Object.entries(two).map(([name, text]) => [name, strToU8(text)]))));
  restructure(book, 0, 'row', 2, 2);
  const data = book.sheets[0];
  const formula = ref => data.cells.get(ref)?.getElementsByTagNameNS(NS, 'f')[0]?.textContent;
  assert.equal(formula('A5'), 'SUM(A1:A4)', 'a range across the new rows grows');
  assert.equal(formula('B4'), 'A4*2', 'shared formulas become plain and move');
  assert.equal(formula('B1'), 'A1*2');
  assert.ok(!data.cells.has('A3') && data.cells.get('A4'), 'cells after move down');
  assert.equal(book.sheets[1].cells.get('A1').getElementsByTagNameNS(NS, 'f')[0].textContent, 'Data!A5+Data!B4', 'other sheets follow');
  assert.equal(book.workbookXml.getElementsByTagNameNS(NS, 'definedName')[0].textContent, 'Data!$A$5', 'and names');
  assert.deepEqual(data.merges, [{ r1: 7, c1: 1, r2: 8, c2: 2 }], 'merged cells move');
  assert.equal(data.root.getElementsByTagNameNS(NS, 'conditionalFormatting')[0].getAttribute('sqref'), 'A1:A5');
  restructure(book, 0, 'row', 2, -3);
  assert.equal(formula('B1'), 'A1*2');
  assert.equal(formula('A2'), 'SUM(A1:A1)', 'deleting rows in a range shrinks it');
  assert.equal(formula('B1'), 'A1*2');
  assert.equal(book.sheets[1].cells.get('A1').getElementsByTagNameNS(NS, 'f')[0].textContent, 'Data!A2+Data!#REF!', 'a deleted cell is #REF!');
  restructure(book, 0, 'col', 1, -1);
  assert.equal(formula('A1'), '#REF!*2', 'deleting a column');
  assert.deepEqual(data.merges, [{ r1: 4, c1: 1, r2: 5, c2: 1 }]);
}

// The editor: the right-click menu, the fill handle, column widths, undo.
{
  const editor2 = mountXlsxEditor(container, bytes, { onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const canvas = container.querySelector('.xlsx-canvas');
  const menu = container.querySelector('.xlsx-menu');
  const bar = container.querySelector('.xlsx-formula');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const mouse = (target, type, x, y, extra = {}) => target.dispatchEvent(new window.MouseEvent(type, { button: 0, bubbles: true, cancelable: true, clientX: x, clientY: y, ...extra }));
  const cellAt = (col, row) => [46 + 64 * (col - 1) + 10, 24 + 20 * (row - 1) + 8];
  const show = (col, row) => { mouse(canvas, 'pointerdown', ...cellAt(col, row)); mouse(canvas, 'pointerup', ...cellAt(col, row)); return bar.value; };
  const choose = label => {
    const button = [...menu.querySelectorAll('button')].find(item => item.textContent === label);
    assert.ok(button, `menu has "${label}": ${[...menu.querySelectorAll('button')].map(item => item.textContent).join(' | ')}`);
    button.click();
  };
  grid.focus();
  // Row header 2, right-click: insert a row above.
  mouse(canvas, 'contextmenu', 20, 24 + 20 + 8);
  assert.equal(menu.hidden, false);
  choose('Insert row above');
  assert.equal(menu.hidden, true);
  assert.equal(show(1, 4), '=SUM(A1:A3)', 'the total moved down and grew');
  assert.equal(show(1, 2), '', 'the new row is empty');
  key(grid, 'z', { ctrlKey: true });
  assert.equal(show(1, 3), '=SUM(A1:A2)', 'undo puts it back');
  key(grid, 'y', { ctrlKey: true });
  assert.equal(show(1, 4), '=SUM(A1:A3)', 'redo again');
  key(grid, 'z', { ctrlKey: true });
  // Cells: delete a column through the menu.
  mouse(canvas, 'contextmenu', ...cellAt(1, 1));
  choose('Delete column');
  assert.equal(show(1, 1), '=#REF!*2', 'formulas pointing at it break, as in Excel');
  key(grid, 'z', { ctrlKey: true });
  assert.equal(show(2, 1), '=A1*2');

  // Type 1 and 2 in D1:D2 and drag the fill handle to D5.
  show(4, 1); key(grid, '1'); key(container.querySelector('.xlsx-cell-editor'), 'Enter');
  key(grid, '2'); key(container.querySelector('.xlsx-cell-editor'), 'Enter');
  mouse(canvas, 'pointerdown', ...cellAt(4, 1));
  mouse(canvas, 'pointermove', ...cellAt(4, 2));
  mouse(canvas, 'pointerup', ...cellAt(4, 2));
  await new Promise(resolve => requestAnimationFrame(resolve));
  const handle = container.querySelector('.xlsx-fill-handle');
  assert.equal(handle.hidden, false, 'the fill handle shows');
  mouse(handle, 'pointerdown', ...cellAt(4, 2));
  mouse(canvas, 'pointermove', ...cellAt(4, 5));
  assert.equal(container.querySelector('.xlsx-fill').hidden, false, 'the cells to fill are marked');
  mouse(canvas, 'pointerup', ...cellAt(4, 5));
  assert.deepEqual([3, 4, 5].map(row => show(4, row)), ['3', '4', '5'], 'the series goes on');
  // A formula filled down moves its references.
  show(2, 2);
  mouse(handle, 'pointerdown', ...cellAt(2, 2));
  mouse(canvas, 'pointermove', ...cellAt(2, 4));
  mouse(canvas, 'pointerup', ...cellAt(2, 4));
  assert.deepEqual([3, 4].map(row => show(2, row)), ['=A3*2', '=A4*2']);
  key(grid, 'z', { ctrlKey: true });
  assert.equal(show(2, 3), 'Note', 'undo puts back what was there');

  // Drag column A's right edge 36 px wider.
  const edge = 46 + 64;
  mouse(canvas, 'pointermove', edge, 12);
  assert.equal(canvas.style.cursor, 'col-resize', 'the edge shows it can be dragged');
  mouse(canvas, 'pointerdown', edge, 12);
  mouse(canvas, 'pointermove', edge + 36, 12);
  mouse(canvas, 'pointerup', edge + 36, 12);
  await editor2.save();
  const widths = new DOMParser().parseFromString(strFromU8(unzipSync(saved)['xl/worksheets/sheet1.xml']), 'application/xml');
  const col = widths.getElementsByTagNameNS(NS, 'col')[0];
  assert.deepEqual([col.getAttribute('min'), col.getAttribute('max'), col.getAttribute('width'), col.getAttribute('customWidth')], ['1', '1', '14.29', '1']);
  // Hide column B from its header's menu, then show it again.
  mouse(canvas, 'contextmenu', 46 + 100 + 30, 12);
  choose('Hide column');
  mouse(canvas, 'contextmenu', 46 + 100 + 30, 12);
  assert.ok(![...menu.querySelectorAll('button')].some(item => item.textContent === 'Unhide columns'), 'column C has nothing hidden');
  key(menu, 'Escape');
  assert.equal(menu.hidden, true);
  key(grid, 'z', { ctrlKey: true });
  editor2.destroy();
}

// The fx button lists the functions, with a filter; picking one puts it in the formula.
{
  const editor3 = mountXlsxEditor(container, bytes, {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const fx = container.querySelector('.xlsx-fx');
  const panel = container.querySelector('.xlsx-functions');
  const filter = panel.querySelector('.xlsx-functions-filter');
  const input = container.querySelector('.xlsx-cell-editor');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const names = () => [...panel.querySelectorAll('.xlsx-function-sig')].map(item => item.textContent.split('(')[0]);
  grid.focus();
  key(grid, 'Home', { ctrlKey: true });
  key(grid, 'ArrowRight'); key(grid, 'ArrowRight'); key(grid, 'ArrowRight');
  fx.click();
  assert.equal(panel.hidden, false, 'fx opens the list');
  assert.equal(document.activeElement, filter, 'with the filter ready to type in');
  assert.equal(names().length, Object.keys((await import('../web/sheet-formula.js')).FUNCTION_HELP).length);
  assert.deepEqual([...panel.querySelectorAll('.xlsx-functions-group')].map(item => item.textContent).slice(0, 2), ['Math', 'Statistics'], 'grouped');
  assert.match(panel.textContent, /Example: =VLOOKUP\(A2, D2:F50, 3, FALSE\)/, 'each has an example');
  filter.value = 'look';
  filter.dispatchEvent(new Event('input', { bubbles: true }));
  assert.deepEqual(names().slice(0, 3), ['HLOOKUP', 'VLOOKUP', 'XLOOKUP'], 'the filter matches names first, then categories');
  filter.value = 'average';
  filter.dispatchEvent(new Event('input', { bubbles: true }));
  assert.deepEqual(names().slice(0, 3), ['AVERAGE', 'AVERAGEA', 'AVERAGEIF'], 'names first');
  assert.ok(names().includes('MEDIAN') === false && names().length >= 3);
  filter.value = 'remainder';
  filter.dispatchEvent(new Event('input', { bubbles: true }));
  assert.deepEqual(names(), ['MOD'], 'and what they do');
  key(filter, 'Enter');
  assert.equal(panel.hidden, true, 'picking one closes the list');
  assert.equal(input.hidden, false);
  assert.equal(input.value, '=MOD(', 'and starts a formula with it');
  input.setRangeText('A1, 2)+', input.selectionStart, input.selectionEnd, 'end');
  input.dispatchEvent(new Event('input', { bubbles: true }));
  fx.dispatchEvent(new window.MouseEvent('pointerdown', { bubbles: true, cancelable: true }));
  fx.click();
  filter.value = 'abs';
  filter.dispatchEvent(new Event('input', { bubbles: true }));
  key(filter, 'Enter');
  assert.equal(input.value, '=MOD(A1, 2)+ABS(', 'while typing, it goes in at the caret');
  fx.click();
  key(filter, 'Escape');
  assert.equal(panel.hidden, true);
  assert.equal(document.activeElement, input, 'Escape goes back to the formula');
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal(input.hidden, false, 'still being typed');
  editor3.destroy();
}

// Formulas returning several cells spill, and are saved as dynamic arrays; newer functions get
// the prefix Excel needs.
{
  const editor4 = mountXlsxEditor(container, bytes, { onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const input = container.querySelector('.xlsx-cell-editor');
  const bar = container.querySelector('.xlsx-formula');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const go = ref => { const { row, col } = { row: Number(ref.slice(1)), col: ref.charCodeAt(0) - 64 }; key(grid, 'Home', { ctrlKey: true }); for (let i = 1; i < row; i++) key(grid, 'ArrowDown'); for (let i = 1; i < col; i++) key(grid, 'ArrowRight'); };
  const enter = text => { key(grid, text[0]); input.value = text; input.dispatchEvent(new Event('input')); key(input, 'Enter'); };
  const texts = () => [...container.querySelectorAll('.xlsx-cell')].map(cell => cell.textContent);
  grid.focus();
  go('D1'); enter('=SORT(A1:A2,1,-1)');
  go('E1'); enter('=SUM(D1:D2)');
  go('F1'); enter('=XLOOKUP(20,A1:A2,B1:B2)');
  await new Promise(resolve => requestAnimationFrame(resolve));
  go('D2');
  assert.equal(bar.value, '', 'a spilled cell has nothing typed in it');
  go('E1');
  assert.equal(container.querySelector('.xlsx-live').textContent, 'E1, 30', 'other formulas read spilled cells');
  go('F1');
  assert.equal(bar.value, '=XLOOKUP(20,A1:A2,B1:B2)', 'prefixes stay out of sight');
  go('G2'); enter('x');
  go('G1'); enter('=UNIQUE(A1:A2)');
  go('G1');
  assert.match(container.querySelector('.xlsx-live').textContent, /#SPILL!/, 'nothing spills over other cells');
  await editor4.save();
  const out = unzipSync(saved);
  const xml = strFromU8(out['xl/worksheets/sheet1.xml']);
  assert.match(xml, /<c r="D1"[^>]* cm="1"[^>]*><f t="array" ref="D1:D2">_xlfn\._xlws\.SORT\(A1:A2,1,-1\)<\/f>/, 'a spilling formula is saved as a dynamic array');
  assert.match(xml, /<f>_xlfn\.XLOOKUP\(20,A1:A2,B1:B2\)<\/f>/);
  assert.ok(out['xl/metadata.xml'] && strFromU8(out['xl/metadata.xml']).includes('fDynamic="1"'));
  assert.match(strFromU8(out['[Content_Types].xml']), /\/xl\/metadata\.xml/);
  assert.match(strFromU8(out['xl/_rels/workbook.xml.rels']), /sheetMetadata/);
  editor4.destroy();
  // Opened again, it spills as before.
  const again = mountXlsxEditor(container, saved, {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  assert.ok(texts().includes('20') && texts().filter(text => text === '10').length >= 2, texts().join('|'));
  again.destroy();
}

// Formatting: underline, strikethrough, font and size, wrap, vertical alignment, borders, merging.
{
  const editor5 = mountXlsxEditor(container, bytes, { onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const canvas = container.querySelector('.xlsx-canvas');
  const toolbar = container.querySelector('.xlsx-toolbar');
  const menu = container.querySelector('.xlsx-menu');
  const tool = label => [...toolbar.querySelectorAll('button')].find(button => button.title.startsWith(label));
  const pick = (label, value) => { const select = toolbar.querySelector(`select[aria-label="${label}"]`); select.value = value; select.dispatchEvent(new Event('change')); };
  const mouse = (type, col, row, extra = {}) => canvas.dispatchEvent(new window.MouseEvent(type, { button: 0, bubbles: true, cancelable: true, clientX: 46 + 64 * (col - 1) + 10, clientY: 24 + 20 * (row - 1) + 8, ...extra }));
  const select = (c1, r1, c2, r2) => { mouse('pointerdown', c1, r1); mouse('pointermove', c2, r2); mouse('pointerup', c2, r2); };
  grid.focus();
  select(1, 1, 2, 2);
  tool('Underline').click();
  tool('Strikethrough').click();
  pick('Font', 'Georgia');
  pick('Font size', '14');
  pick('Vertical alignment', 'top');
  tool('Wrap text').click();
  assert.equal(tool('Underline').getAttribute('aria-pressed'), 'true');
  assert.equal(toolbar.querySelector('select[aria-label="Font"]').value, 'Georgia');
  tool('Borders').click();
  assert.equal(menu.hidden, false, 'borders open a menu');
  [...menu.querySelectorAll('button')].find(button => button.textContent === 'Outside borders').click();
  await new Promise(resolve => requestAnimationFrame(resolve));
  assert.ok(container.querySelectorAll('.xlsx-border').length >= 4, 'borders are drawn');
  select(4, 5, 5, 6);
  tool('Merge').click();
  assert.equal(tool('Merge').getAttribute('aria-pressed'), 'true', 'merged');
  await editor5.save();
  const out = unzipSync(saved);
  const sheetXml = strFromU8(out['xl/worksheets/sheet1.xml']);
  const stylesXml = strFromU8(out['xl/styles.xml']);
  assert.match(sheetXml, /<mergeCells count="1"><mergeCell ref="D5:E6"\/><\/mergeCells>/);
  assert.ok(sheetXml.indexOf('<sheetProtection') < sheetXml.indexOf('<mergeCells'), 'in its place among the sheet parts (after sheetProtection)');
  assert.match(stylesXml, /<font><strike\/><u\/><sz val="14"\/><name val="Georgia"\/><\/font>/);
  assert.match(stylesXml, /<alignment vertical="top" wrapText="1"\/>/);
  assert.match(stylesXml, /<border><left style="thin"><color auto="1"\/><\/left><right\/><top style="thin"><color auto="1"\/><\/top><bottom\/><diagonal\/><\/border>/, 'the top-left cell has its outside edges');
  tool('Merge').click();
  assert.equal(tool('Merge').getAttribute('aria-pressed'), 'false', 'and unmerged');
  editor5.destroy();
}

// Freeze panes: the top row stays while the rest scrolls, and is saved.
{
  const editor6 = mountXlsxEditor(container, bytes, { onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const canvas = container.querySelector('.xlsx-canvas');
  const menu = container.querySelector('.xlsx-menu');
  const toolbar = container.querySelector('.xlsx-toolbar');
  const freezeButton = [...toolbar.querySelectorAll('button')].find(button => button.title === 'Freeze panes');
  grid.focus();
  freezeButton.click();
  [...menu.querySelectorAll('button')].find(button => button.textContent === 'Freeze top row').click();
  grid.scrollTop = 400;
  grid.dispatchEvent(new Event('scroll'));
  await new Promise(resolve => requestAnimationFrame(resolve));
  const pinnedHead = [...container.querySelectorAll('.xlsx-row-head.is-frozen')].map(head => head.textContent);
  assert.deepEqual(pinnedHead, ['1'], 'row 1 stays in view');
  assert.ok(container.querySelector('.xlsx-freeze-line'), 'its edge is drawn');
  // A click just under the column headers lands on row 1, though the sheet is scrolled.
  canvas.dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, bubbles: true, cancelable: true, clientX: 46 + 10, clientY: 400 + 24 + 8 }));
  canvas.dispatchEvent(new window.MouseEvent('pointerup', { button: 0, bubbles: true, cancelable: true, clientX: 46 + 10, clientY: 400 + 24 + 8 }));
  assert.equal(container.querySelector('.xlsx-address').textContent, 'A1');
  await editor6.save();
  assert.match(strFromU8(unzipSync(saved)['xl/worksheets/sheet1.xml']), /<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"\/><\/sheetView><\/sheetViews><sheetData>/, 'saved before the data, as the format wants');
  freezeButton.click();
  [...menu.querySelectorAll('button')].find(button => button.textContent === 'Unfreeze').click();
  await new Promise(resolve => requestAnimationFrame(resolve));
  assert.equal(container.querySelectorAll('.xlsx-row-head.is-frozen').length, 0, 'unfrozen');
  editor6.destroy();
}

// Sorting moves whole rows (formulas with them) and keeps the header; filtering hides rows.
{
  const table = `<worksheet xmlns="${NS}"><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Name</t></is></c><c r="B1" t="inlineStr"><is><t>Score</t></is></c><c r="C1" t="inlineStr"><is><t>Double</t></is></c></row>
<row r="2"><c r="A2" t="inlineStr"><is><t>Cara</t></is></c><c r="B2"><v>7</v></c><c r="C2"><f>B2*2</f><v>14</v></c></row>
<row r="3"><c r="A3" t="inlineStr"><is><t>Ana</t></is></c><c r="B3"><v>9</v></c><c r="C3"><f>B3*2</f><v>18</v></c></row>
<row r="4"><c r="A4" t="inlineStr"><is><t>Bob</t></is></c><c r="B4"><v>3</v></c><c r="C4"><f>B4*2</f><v>6</v></c></row>
</sheetData></worksheet>`;
  const tableBytes = zipSync(Object.fromEntries(Object.entries({ ...files, 'xl/worksheets/sheet1.xml': table }).map(([name, text]) => [name, strToU8(text)])));
  const editor7 = mountXlsxEditor(container, tableBytes, { onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const canvas = container.querySelector('.xlsx-canvas');
  const toolbar = container.querySelector('.xlsx-toolbar');
  const bar = container.querySelector('.xlsx-formula');
  const tool = label => [...toolbar.querySelectorAll('button')].find(button => button.title.startsWith(label));
  const mouse = (type, col, row) => canvas.dispatchEvent(new window.MouseEvent(type, { button: 0, bubbles: true, cancelable: true, clientX: 46 + 64 * (col - 1) + 10, clientY: 24 + 20 * (row - 1) + 8 }));
  const show = (col, row) => { mouse('pointerdown', col, row); mouse('pointerup', col, row); return bar.value; };
  grid.focus();
  show(2, 3);
  tool('Sort Z to A').click();
  assert.deepEqual([2, 3, 4].map(row => show(1, row)), ['Ana', 'Cara', 'Bob'], 'sorted by score, largest first, under the header');
  assert.equal(show(1, 1), 'Name', 'the header stays');
  assert.deepEqual([2, 3, 4].map(row => show(3, row)), ['=B2*2', '=B3*2', '=B4*2'], 'formulas move with their rows');
  show(1, 2);
  tool('Sort A to Z').click();
  assert.deepEqual([2, 3, 4].map(row => show(1, row)), ['Ana', 'Bob', 'Cara'], 'by name');

  tool('Filter').click();
  assert.equal(tool('Filter').getAttribute('aria-pressed'), 'true');
  await new Promise(resolve => requestAnimationFrame(resolve));
  const buttons = container.querySelectorAll('.xlsx-filter-button');
  assert.equal(buttons.length, 3, 'a dropdown on each header');
  buttons[0].dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }));
  const panel = container.querySelector('.xlsx-filter-panel');
  assert.equal(panel.hidden, false);
  const items = () => [...panel.querySelectorAll('.xlsx-filter-item:not(.xlsx-filter-all)')];
  assert.deepEqual(items().map(item => item.textContent.trim()), ['Ana', 'Bob', 'Cara']);
  const search = panel.querySelector('.xlsx-filter-search');
  search.value = 'bo';
  search.dispatchEvent(new Event('input'));
  assert.deepEqual(items().map(item => item.textContent.trim()), ['Bob'], 'the search narrows the list');
  items()[0].querySelector('input').click();
  search.value = '';
  search.dispatchEvent(new Event('input'));
  [...panel.querySelectorAll('button')].find(button => button.textContent === 'OK').click();
  assert.equal(panel.hidden, true);
  await new Promise(resolve => requestAnimationFrame(resolve));
  const rowHeads = [...container.querySelectorAll('.xlsx-row-head')].map(head => head.textContent);
  assert.ok(rowHeads.includes('2') && !rowHeads.includes('3') && rowHeads.includes('4'), `Bob's row is hidden: ${rowHeads.slice(0, 5)}`);
  assert.ok(container.querySelector('.xlsx-filter-button.is-active'), 'the filtered column shows it');
  await editor7.save();
  const out = unzipSync(saved);
  const xml = strFromU8(out['xl/worksheets/sheet1.xml']);
  assert.match(xml, /<row r="3"[^>]* hidden="1"/);
  assert.match(xml, /<autoFilter ref="A1:C4"><filterColumn colId="0"><filters><filter val="Ana"\/><filter val="Cara"\/><\/filters><\/filterColumn><\/autoFilter>/);
  assert.match(strFromU8(out['xl/workbook.xml']), /<definedNames><definedName name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">'Data'!\$A\$1:\$C\$4<\/definedName><\/definedNames>/);
  // Sorting a filtered table sorts the rows shown, among themselves; Bob stays hidden in his place.
  show(2, 2);
  tool('Sort A to Z').click();
  await new Promise(resolve => requestAnimationFrame(resolve));
  const after = [...container.querySelectorAll('.xlsx-row-head')].map(head => head.textContent);
  assert.ok(after.includes('2') && !after.includes('3') && after.includes('4'), `row 3 still hidden: ${after.slice(0, 5)}`);
  // Row 3 is hidden, so row 4 is drawn where row 3 would be.
  assert.deepEqual([2, 3].map(row => show(1, row)), ['Cara', 'Ana'], 'the shown rows sorted by score');
  assert.equal(container.querySelector('.xlsx-address').textContent, 'A4');
  tool('Filter').click();
  await new Promise(resolve => requestAnimationFrame(resolve));
  assert.ok([...container.querySelectorAll('.xlsx-row-head')].some(head => head.textContent === '4'), 'removing the filter shows every row');
  assert.equal(container.querySelectorAll('.xlsx-filter-button').length, 0);
  editor7.destroy();
}

// Find and replace.
{
  const editor8 = mountXlsxEditor(container, bytes, { onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const find = container.querySelector('.xlsx-find');
  const [findInput, replaceInput] = find.querySelectorAll('input[type="text"]');
  const count = find.querySelector('.xlsx-find-count');
  const address = container.querySelector('.xlsx-address');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const type = (input, text) => { input.value = text; input.dispatchEvent(new Event('input')); };
  grid.focus();
  key(grid, 'f', { ctrlKey: true });
  assert.equal(find.hidden, false, 'Ctrl+F opens it');
  assert.equal(document.activeElement, findInput);
  type(findInput, 'A1');
  assert.equal(count.textContent, '2 found', 'B1 (=A1*2) and A3 (=SUM(A1:A2)) have it typed in them');
  key(findInput, 'Enter');
  assert.equal(address.textContent, 'B1');
  assert.equal(count.textContent, '1 of 2');
  key(findInput, 'Enter');
  assert.equal(address.textContent, 'A3');
  key(findInput, 'Enter');
  assert.equal(address.textContent, 'B1', 'and round again');
  key(findInput, 'Enter', { shiftKey: true });
  assert.equal(address.textContent, 'A3', 'Shift+Enter goes back');
  type(findInput, '30.00');
  assert.equal(count.textContent, '1 of 1', 'what cells show is found too (A3 shows 30.00 €)');
  type(findInput, 'note');
  key(findInput, 'Enter');
  assert.equal(address.textContent, 'B3', 'case is ignored unless asked');
  type(replaceInput, 'Memo');
  key(replaceInput, 'Enter');
  assert.equal(container.querySelector('.xlsx-formula').value, 'Memo', 'Enter in the replacement replaces');
  type(findInput, 'A1');
  [...find.querySelectorAll('button')].find(button => button.textContent === 'Replace all').click();
  type(replaceInput, '');
  assert.equal(count.textContent, 'Replaced 2');
  key(grid, 'ArrowUp');
  grid.focus();
  key(grid, 'Home', { ctrlKey: true });
  key(grid, 'ArrowRight');
  assert.equal(container.querySelector('.xlsx-formula').value, '=Memo*2', 'formulas are replaced in too');
  key(grid, 'z', { ctrlKey: true });
  assert.equal(container.querySelector('.xlsx-formula').value, '=A1*2', 'and Replace all undoes in one step');
  key(findInput, 'Escape');
  assert.equal(find.hidden, true);
  editor8.destroy();
}

// Sheets: add, point at another sheet's cells, rename, duplicate, move, delete, undo.
{
  const editor9 = mountXlsxEditor(container, bytes, { onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const canvas = container.querySelector('.xlsx-canvas');
  const menu = container.querySelector('.xlsx-menu');
  const bar = container.querySelector('.xlsx-formula');
  const input = container.querySelector('.xlsx-cell-editor');
  const tabNames = () => [...container.querySelectorAll('.xlsx-tab:not(.xlsx-tab-add)')].map(tab => tab.textContent);
  const tab = name => [...container.querySelectorAll('.xlsx-tab')].find(item => item.textContent === name);
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const mouse = (type, col, row) => canvas.dispatchEvent(new window.MouseEvent(type, { button: 0, bubbles: true, cancelable: true, clientX: 46 + 64 * (col - 1) + 10, clientY: 24 + 20 * (row - 1) + 8 }));
  const tabMenu = (name, label) => {
    tab(name).dispatchEvent(new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 10, clientY: 10 }));
    const button = [...menu.querySelectorAll('button')].find(item => item.textContent === label);
    assert.ok(button, `"${label}" in ${[...menu.querySelectorAll('button')].map(item => item.textContent)}`);
    button.click();
  };
  grid.focus();
  tab('+').click();
  assert.deepEqual(tabNames(), ['Data', 'Sheet2'], 'a sheet is added and shown');
  assert.equal(container.querySelector('.xlsx-tab[aria-selected="true"]').textContent, 'Sheet2');
  // In Sheet2!A1, start a formula and point at Data!A3.
  key(grid, '=');
  tab('Data').dispatchEvent(new window.MouseEvent('mousedown', { bubbles: true, cancelable: true }));
  tab('Data').click();
  assert.equal(container.querySelector('.xlsx-tab[aria-selected="true"]').textContent, 'Data', 'the other sheet shows');
  assert.equal(document.activeElement, bar, 'and the formula bar keeps the typing');
  mouse('pointerdown', 1, 3);
  mouse('pointerup', 1, 3);
  assert.equal(bar.value, '=Data!A3', 'its cells go in named by their sheet');
  key(bar, 'Enter');
  assert.equal(container.querySelector('.xlsx-tab[aria-selected="true"]').textContent, 'Sheet2', 'Enter goes back to the cell');
  key(grid, 'ArrowUp');
  assert.equal(bar.value, '=Data!A3');
  assert.equal(container.querySelector('.xlsx-live').textContent, 'A1, 30');
  // Rename Data: the formula follows.
  tab('Data').dispatchEvent(new window.MouseEvent('dblclick', { bubbles: true }));
  const rename = container.querySelector('.xlsx-tab-input');
  rename.value = 'My Data';
  key(rename, 'Enter');
  assert.deepEqual(tabNames(), ['My Data', 'Sheet2']);
  key(grid, 'Home', { ctrlKey: true });
  tab('Sheet2').click();
  assert.equal(bar.value, "='My Data'!A3", 'formulas follow a renamed sheet');
  tabMenu('Sheet2', 'Move left');
  assert.deepEqual(tabNames(), ['Sheet2', 'My Data']);
  tabMenu('My Data', 'Duplicate');
  assert.deepEqual(tabNames(), ['Sheet2', 'My Data', 'My Data (2)']);
  tabMenu('My Data', 'Delete "My Data"');
  assert.deepEqual(tabNames(), ['Sheet2', 'My Data (2)']);
  tab('Sheet2').click();
  assert.equal(bar.value, '=#REF!', 'references to a deleted sheet break, as in Excel');
  key(grid, 'z', { ctrlKey: true });
  assert.deepEqual(tabNames(), ['Sheet2', 'My Data', 'My Data (2)'], 'undo brings the sheet back');
  tab('Sheet2').click();
  assert.equal(bar.value, "='My Data'!A3", 'with what pointed at it');
  await editor9.save();
  const out = unzipSync(saved);
  const book = strFromU8(out['xl/workbook.xml']);
  assert.match(book, /<sheet name="Sheet2" sheetId="2" r:id="rId\d+"\/><sheet name="My Data" sheetId="1" r:id="rId1"\/><sheet name="My Data \(2\)" sheetId="3" r:id="rId\d+"\/>/, book.match(/<sheets>.*<\/sheets>/)?.[0]);
  const rels = strFromU8(out['xl/_rels/workbook.xml.rels']);
  assert.equal((rels.match(/\/worksheet"/g) || []).length, 3);
  assert.equal((strFromU8(out['[Content_Types].xml']).match(/worksheet\+xml/g) || []).length, 2, 'the two new sheets are declared (the first relies on its default)');
  assert.ok(out['xl/worksheets/sheet2.xml'] && out['xl/worksheets/sheet3.xml']);
  // And it opens again.
  const again = mountXlsxEditor(container, saved, {});
  assert.deepEqual([...container.querySelectorAll('.xlsx-tab:not(.xlsx-tab-add)')].map(item => item.textContent), ['Sheet2', 'My Data', 'My Data (2)']);
  again.destroy();
  editor9.destroy();
}

// Conditional formatting is shown: rules, colour scales, data bars.
{
  const rules = `<conditionalFormatting sqref="A1:A3"><cfRule type="cellIs" dxfId="0" priority="2" operator="greaterThan"><formula>15</formula></cfRule></conditionalFormatting>`
    + `<conditionalFormatting sqref="B1:B2"><cfRule type="expression" dxfId="1" priority="1"><formula>$A1&gt;$B1</formula></cfRule></conditionalFormatting>`
    + `<conditionalFormatting sqref="C1:C3"><cfRule type="colorScale" priority="3"><colorScale><cfvo type="min"/><cfvo type="max"/><color rgb="FFFFFFFF"/><color rgb="FF000000"/></colorScale></cfRule></conditionalFormatting>`
    + `<conditionalFormatting sqref="D1:D2"><cfRule type="dataBar" priority="4"><dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar></cfRule></conditionalFormatting>`
    + `<conditionalFormatting sqref="E1:E3"><cfRule type="duplicateValues" dxfId="0" priority="5"/></conditionalFormatting>`;
  const data = `<worksheet xmlns="${NS}"><sheetData>
<row r="1"><c r="A1"><v>10</v></c><c r="B1"><v>1</v></c><c r="C1"><v>0</v></c><c r="D1"><v>5</v></c><c r="E1" t="inlineStr"><is><t>x</t></is></c></row>
<row r="2"><c r="A2"><v>20</v></c><c r="B2"><v>50</v></c><c r="C2"><v>5</v></c><c r="D2"><v>10</v></c><c r="E2" t="inlineStr"><is><t>X</t></is></c></row>
<row r="3"><c r="A3"><f>SUM(A1:A2)</f><v>30</v></c><c r="C3"><v>10</v></c><c r="E3" t="inlineStr"><is><t>y</t></is></c></row>
</sheetData>${rules}</worksheet>`;
  const styles = `<styleSheet xmlns="${NS}"><fonts count="1"><font><sz val="11"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs><dxfs count="2"><dxf><font><b/><color rgb="FF9C0006"/></font><fill><patternFill><bgColor rgb="FFFFC7CE"/></patternFill></fill></dxf><dxf><fill><patternFill><bgColor rgb="FFC6EFCE"/></patternFill></fill></dxf></dxfs></styleSheet>`;
  const book = openXlsx(zipSync(Object.fromEntries(Object.entries({ ...files, 'xl/worksheets/sheet1.xml': data, 'xl/styles.xml': styles }).map(([name, text]) => [name, strToU8(text)]))));
  const shown = conditionalFormats(book, 0);
  assert.equal(shown.get('A1'), undefined, '10 is not over 15');
  assert.deepEqual(shown.get('A2'), { bold: true, color: '#9C0006', fill: '#FFC7CE' }, 'cell rules apply their format');
  assert.equal(shown.get('A3').fill, '#FFC7CE', 'formulas count with their results');
  assert.equal(shown.get('B1').fill, '#C6EFCE', 'formula rules move with each cell: $A1>$B1');
  assert.equal(shown.get('B2'), undefined, '20 > 50 is false');
  assert.deepEqual(['C1', 'C2', 'C3'].map(ref => shown.get(ref).fill), ['#ffffff', '#808080', '#000000'], 'colour scales blend');
  assert.deepEqual(['D1', 'D2'].map(ref => shown.get(ref).bar.share), [0, 1], 'data bars');
  assert.ok(shown.get('E1') && shown.get('E2') && !shown.get('E3'), 'duplicates, ignoring case');
  const viewer = mountXlsxEditor(container, zipSync(Object.fromEntries(Object.entries({ ...files, 'xl/worksheets/sheet1.xml': data, 'xl/styles.xml': styles }).map(([name, text]) => [name, strToU8(text)]))), {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  const cellA2 = [...container.querySelectorAll('.xlsx-cell')].find(cell => cell.textContent === '20');
  assert.match(cellA2.style.cssText, /background: (rgb\(255, 199, 206\)|#ffc7ce)/i, 'and drawn');
  viewer.destroy();
}

// Data validation: dropdown lists, hints, and values a rule does not allow.
{
  const data = `<worksheet xmlns="${NS}"><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Red</t></is></c></row>
<row r="2"><c r="A2" t="inlineStr"><is><t>Blue</t></is></c></row>
</sheetData><dataValidations count="4">
<dataValidation type="list" allowBlank="1" showInputMessage="1" showErrorMessage="1" promptTitle="Answer" prompt="Pick yes or no" sqref="C1:C5"><formula1>"Yes,No"</formula1></dataValidation>
<dataValidation type="whole" allowBlank="1" showErrorMessage="1" error="From 1 to 10" sqref="D1:D5"><formula1>1</formula1><formula2>10</formula2></dataValidation>
<dataValidation type="list" sqref="E1"><formula1>$A$1:$A$2</formula1></dataValidation>
<dataValidation type="custom" errorStyle="warning" showErrorMessage="1" error="Short words only" sqref="F1"><formula1>LEN(F1)&lt;4</formula1></dataValidation>
</dataValidations></worksheet>`;
  const valid = mountXlsxEditor(container, zipSync(Object.fromEntries(Object.entries({ ...files, 'xl/worksheets/sheet1.xml': data }).map(([name, text]) => [name, strToU8(text)]))), { onSave: async out => { saved = out; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const input = container.querySelector('.xlsx-cell-editor');
  const bar = container.querySelector('.xlsx-formula');
  const menu = container.querySelector('.xlsx-menu');
  const button = container.querySelector('.xlsx-valid-button');
  const tip = container.querySelector('.xlsx-prompt');
  const note = container.querySelector('.xlsx-note');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const go = (col, row) => { key(grid, 'Home', { ctrlKey: true }); for (let i = 1; i < row; i++) key(grid, 'ArrowDown'); for (let i = 1; i < col; i++) key(grid, 'ArrowRight'); };
  const typeIn = text => { key(grid, text[0]); input.value = text; input.dispatchEvent(new Event('input')); key(input, 'Enter'); };
  grid.focus();
  go(3, 1);
  await new Promise(resolve => requestAnimationFrame(resolve));
  assert.equal(button.hidden, false, 'a list cell has a dropdown');
  assert.equal(tip.hidden, false);
  assert.equal(tip.textContent, 'AnswerPick yes or no', 'and its hint');
  button.dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }));
  assert.deepEqual([...menu.querySelectorAll('button')].map(item => item.textContent), ['Yes', 'No']);
  [...menu.querySelectorAll('button')][1].click();
  assert.equal(bar.value, 'No', 'picking one fills the cell');
  go(3, 2);
  typeIn('Maybe');
  assert.equal(input.hidden, false, 'a value not in the list keeps the edit open');
  assert.match(note.textContent, /does not match the rules/);
  key(input, 'Escape');
  go(5, 1);
  await new Promise(resolve => requestAnimationFrame(resolve));
  key(grid, 'ArrowDown', { altKey: true });
  assert.deepEqual([...menu.querySelectorAll('button')].map(item => item.textContent), ['Red', 'Blue'], 'lists from cells, with Alt+Down');
  key(menu, 'Escape');
  go(4, 1);
  typeIn('50');
  assert.equal(input.hidden, false);
  assert.match(note.textContent, /From 1 to 10/, 'its own message');
  input.value = '7';
  key(input, 'Enter');
  assert.equal(input.hidden, true, 'an allowed value is taken');
  go(6, 1);
  typeIn('lengthy');
  assert.equal(input.hidden, true, 'a warning lets it through');
  assert.match(note.textContent, /Short words only/);
  go(6, 1);
  assert.equal(bar.value, 'lengthy');
  valid.destroy();
}

// Links, comments, pictures and charts are shown.
{
  const REL = 'http://schemas.openxmlformats.org/package/2006/relationships';
  const R = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
  const XDR = 'http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing';
  const A = 'http://schemas.openxmlformats.org/drawingml/2006/main';
  const sheetXml = `<worksheet xmlns="${NS}" xmlns:r="${R}"><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Site</t></is></c><c r="B1" t="inlineStr"><is><t>Bad</t></is></c><c r="C1" t="inlineStr"><is><t>Jump</t></is></c></row>
</sheetData><hyperlinks><hyperlink ref="A1" r:id="rId1" tooltip="Our site"/><hyperlink ref="B1" r:id="rId2"/><hyperlink ref="C1" location="'Data'!B3"/></hyperlinks><drawing r:id="rId3"/></worksheet>`;
  const anchor = (from, to, inner) => `<xdr:twoCellAnchor><xdr:from><xdr:col>${from[0]}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>${from[1]}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>${to[0]}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>${to[1]}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>${inner}<xdr:clientData/></xdr:twoCellAnchor>`;
  const parts = {
    ...files,
    'xl/worksheets/sheet1.xml': sheetXml,
    'xl/worksheets/_rels/sheet1.xml.rels': `<Relationships xmlns="${REL}"><Relationship Id="rId1" Type="${R}/hyperlink" Target="https://example.com/" TargetMode="External"/><Relationship Id="rId2" Type="${R}/hyperlink" Target="javascript:alert(1)" TargetMode="External"/><Relationship Id="rId3" Type="${R}/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId4" Type="${R}/comments" Target="../comments1.xml"/></Relationships>`,
    'xl/comments1.xml': `<comments xmlns="${NS}"><authors><author>Ana</author></authors><commentList><comment ref="B2" authorId="0"><text><r><t>Check this</t></r></text></comment></commentList></comments>`,
    'xl/drawings/drawing1.xml': `<xdr:wsDr xmlns:xdr="${XDR}" xmlns:a="${A}" xmlns:r="${R}">${anchor([3, 1], [5, 6], `<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="Logo"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/></xdr:blipFill><xdr:spPr/></xdr:pic>`)}${anchor([6, 1], [9, 8], `<xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="3" name="Chart 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId2"/></a:graphicData></a:graphic></xdr:graphicFrame>`)}</xdr:wsDr>`,
    'xl/drawings/_rels/drawing1.xml.rels': `<Relationships xmlns="${REL}"><Relationship Id="rId1" Type="${R}/image" Target="../media/image1.png"/><Relationship Id="rId2" Type="${R}/chart" Target="../charts/chart1.xml"/></Relationships>`,
    'xl/charts/chart1.xml': `<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="${A}"><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title></c:chart></c:chartSpace>`,
  };
  const encoded = Object.fromEntries(Object.entries(parts).map(([name, text]) => [name, strToU8(text)]));
  encoded['xl/media/image1.png'] = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
  if (!window.URL.createObjectURL) window.URL.createObjectURL = () => 'blob:picture';
  globalThis.URL.createObjectURL ||= window.URL.createObjectURL;
  globalThis.URL.revokeObjectURL ||= () => {};
  globalThis.Blob ||= window.Blob;
  const opened = [];
  window.open = (url, target, features) => { opened.push([url, target, features]); return null; };
  globalThis.window.open = window.open;
  const view = mountXlsxEditor(container, zipSync(encoded), {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  const canvas = container.querySelector('.xlsx-canvas');
  const mouse = (type, col, row, extra = {}) => canvas.dispatchEvent(new window.MouseEvent(type, { button: 0, bubbles: true, cancelable: true, clientX: 46 + 64 * (col - 1) + 10, clientY: 24 + 20 * (row - 1) + 8, ...extra }));
  const site = [...container.querySelectorAll('.xlsx-cell')].find(cell => cell.textContent === 'Site');
  assert.match(site.style.cssText, /underline/, 'links look like links');
  assert.match(site.title, /Our site/);
  mouse('pointerdown', 1, 1, { ctrlKey: true });
  assert.deepEqual(opened, [['https://example.com/', '_blank', 'noopener,noreferrer']], 'Ctrl+click opens it in a new tab');
  mouse('pointerdown', 2, 1, { ctrlKey: true });
  assert.equal(opened.length, 1, 'but not a script link');
  assert.match(container.querySelector('.xlsx-note').textContent, /Only web and e-mail links/);
  mouse('pointerdown', 3, 1, { ctrlKey: true });
  assert.equal(container.querySelector('.xlsx-address').textContent, 'B3', 'a link to a place goes there');
  assert.ok(container.querySelector('.xlsx-comment-mark'), 'comments are marked');
  mouse('pointermove', 2, 2);
  const tip = container.querySelector('.xlsx-comment-tip');
  assert.equal(tip.hidden, false);
  assert.equal(tip.textContent, 'AnaCheck this', 'and shown on hover');
  const picture = container.querySelector('img.xlsx-picture');
  assert.ok(picture && picture.alt === 'Logo', 'pictures are drawn');
  assert.equal(picture.style.left, `${46 + 64 * 3}px`, 'where they are anchored');
  assert.equal(picture.style.width, `${64 * 2}px`);
  assert.match(container.querySelector('.xlsx-chart').textContent, /Sales/, 'charts show where they are, with their title');
  view.destroy();
}

// The clipboard: tables from other apps with their look, copying as HTML, paste special.
{
  globalThis.DOMParser = window.DOMParser;
  const excel = `<html><head><style>.xl65 {background:#FFFF00; font-weight:700}</style></head><body><table>
<tr><td class="xl65" x:num="1250.5">1,250.50 €</td><td style="color:#FF0000;font-style:italic">Hi<br>there</td></tr>
<tr><td colspan="2">Wide</td><td data-sheets-value='{"1":3,"3":0.25}'>25%</td></tr></table><script>window.hacked = true</script></body></html>`;
  const rows = readHtmlTable(excel);
  assert.deepEqual(rows[0][0], { input: '1250.5', change: { fill: '#FFFF00', bold: true } }, "Excel's numbers and class styles");
  assert.deepEqual(rows[0][1], { input: 'Hi\nthere', change: { color: '#FF0000', italic: true } });
  assert.deepEqual(rows[1].map(item => item.input), ['Wide', '', '0.25'], 'spans leave room; Google Sheets numbers');
  assert.equal(window.hacked, undefined, 'nothing in it runs');

  const editor10 = mountXlsxEditor(container, bytes, { onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const bar = container.querySelector('.xlsx-formula');
  const menu = container.querySelector('.xlsx-menu');
  const canvas = container.querySelector('.xlsx-canvas');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const go = (col, row) => { key(grid, 'Home', { ctrlKey: true }); for (let i = 1; i < row; i++) key(grid, 'ArrowDown'); for (let i = 1; i < col; i++) key(grid, 'ArrowRight'); };
  const clip = (type, data = {}) => {
    const event = new window.Event(type, { bubbles: true, cancelable: true });
    const written = {};
    event.clipboardData = { getData: kind => data[kind] || '', setData: (kind, value) => { written[kind] = value; } };
    document.dispatchEvent(event);
    return written;
  };
  const special = (label, col, row) => {
    canvas.dispatchEvent(new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 46 + 64 * (col - 1) + 10, clientY: 24 + 20 * (row - 1) + 8 }));
    [...menu.querySelectorAll('button')].find(item => item.textContent === label).click();
  };
  grid.focus();
  // Paste Excel's table at G1.
  go(7, 1);
  clip('paste', { 'text/plain': '1,250.50 €\tHi there\nWide\t\t25%', 'text/html': excel });
  go(7, 1);
  assert.equal(bar.value, '1250.5', 'the number, not its text');
  go(8, 1);
  assert.equal(container.querySelector('.xlsx-live').textContent, 'H1, Hi\nthere', 'line breaks kept');
  // Copy A3 (=SUM(A1:A2), shown as 30.00 €): HTML for other apps.
  go(1, 3);
  const copied = clip('copy');
  assert.equal(copied['text/plain'], '30.00 €');
  assert.match(copied['text/html'], /<td x:num="30" style="text-align:right[^"]*">30\.00 €<\/td>/);
  // Paste special at G1: values only, then formats only.
  go(7, 1);
  special('Paste values only', 7, 1);
  go(7, 1);
  assert.equal(bar.value, '30', 'the value, not the formula');
  go(1, 3);
  clip('copy');
  go(7, 1);
  special('Paste formats only', 7, 1);
  go(7, 1);
  assert.equal(container.querySelector('.xlsx-live').textContent, 'G1, 30.00 €', "the copied cell's number format");
  // Transposed: A1:A2 across G2:H2.
  canvas.dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, bubbles: true, cancelable: true, clientX: 46 + 10, clientY: 24 + 8 }));
  canvas.dispatchEvent(new window.MouseEvent('pointermove', { button: 0, bubbles: true, cancelable: true, clientX: 46 + 10, clientY: 24 + 20 + 8 }));
  canvas.dispatchEvent(new window.MouseEvent('pointerup', { button: 0, bubbles: true, cancelable: true, clientX: 46 + 10, clientY: 24 + 20 + 8 }));
  clip('copy');
  go(7, 2);
  special('Paste transposed', 7, 2);
  go(7, 2);
  assert.equal(bar.value, '10');
  go(8, 2);
  assert.equal(bar.value, '20', 'rows become columns');
  editor10.destroy();
}

// Tables: drawn in their style; rows can be inserted and deleted, the table following.
{
  const REL = 'http://schemas.openxmlformats.org/package/2006/relationships';
  const R = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
  const data = `<worksheet xmlns="${NS}" xmlns:r="${R}"><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Name</t></is></c><c r="B1" t="inlineStr"><is><t>Qty</t></is></c></row>
<row r="2"><c r="A2" t="inlineStr"><is><t>Pen</t></is></c><c r="B2"><v>3</v></c></row>
<row r="3"><c r="A3" t="inlineStr"><is><t>Ink</t></is></c><c r="B3"><v>5</v></c></row>
</sheetData><tableParts count="1"><tablePart r:id="rId1"/></tableParts></worksheet>`;
  const parts = { ...files, 'xl/worksheets/sheet1.xml': data,
    'xl/worksheets/_rels/sheet1.xml.rels': `<Relationships xmlns="${REL}"><Relationship Id="rId1" Type="${R}/table" Target="../tables/table1.xml"/></Relationships>`,
    'xl/tables/table1.xml': `<table xmlns="${NS}" id="1" name="Stock" displayName="Stock" ref="A1:B3"><autoFilter ref="A1:B3"/><tableColumns count="2"><tableColumn id="1" name="Name"/><tableColumn id="2" name="Qty"/></tableColumns><tableStyleInfo name="TableStyleMedium2" showRowStripes="1"/></table>` };
  const editor11 = mountXlsxEditor(container, zipSync(Object.fromEntries(Object.entries(parts).map(([name, text]) => [name, strToU8(text)]))), { onSave: async out => { saved = out; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const canvas = container.querySelector('.xlsx-canvas');
  const menu = container.querySelector('.xlsx-menu');
  const header = [...container.querySelectorAll('.xlsx-cell')].find(cell => cell.textContent === 'Name');
  assert.match(header.style.cssText, /background: (rgb\(68, 114, 196\)|#4472c4)/i, 'headers in the style colour');
  assert.match(header.style.cssText, /color: (rgb\(255, 255, 255\)|#fff)/i);
  const row = (label, r) => {
    canvas.dispatchEvent(new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 20, clientY: 24 + 20 * (r - 1) + 8 }));
    [...menu.querySelectorAll('button')].find(item => item.textContent === label).click();
  };
  row('Insert row above', 3);
  await editor11.save();
  assert.match(strFromU8(unzipSync(saved)['xl/tables/table1.xml']), /ref="A1:B4"><autoFilter ref="A1:B4"\/>/, 'a row inserted inside grows the table');
  row('Delete row', 1);
  assert.match(container.querySelector('.xlsx-note').textContent, /header row of Stock/, 'but its header row stays');
  canvas.dispatchEvent(new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 46 + 64 + 10, clientY: 12 }));
  [...menu.querySelectorAll('button')].find(item => item.textContent === 'Delete column').click();
  await editor11.save();
  assert.match(strFromU8(unzipSync(saved)['xl/tables/table1.xml']), /ref="A1:A4".*<tableColumns count="1"><tableColumn id="1" name="Name"\/><\/tableColumns>/s, 'a column deleted inside a table takes its table column');
  for (let i = 0; i < 2; i++) container.querySelector('.xlsx-scroll').dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true }));
  await editor11.save();
  assert.match(strFromU8(unzipSync(saved)['xl/tables/table1.xml']), /ref="A1:B3"/, 'undo puts the table back as it was');
  editor11.destroy();
}

// Formulas saved with an empty value (as openpyxl writes them) are calculated on opening.
{
  const data = `<worksheet xmlns="${NS}"><sheetData><row r="1"><c r="A1"><v>2</v></c><c r="B1"><f>A1*21</f><v/></c></row></sheetData></worksheet>`;
  const book = openXlsx(zipSync(Object.fromEntries(Object.entries({ ...files, 'xl/worksheets/sheet1.xml': data }).map(([name, text]) => [name, strToU8(text)]))));
  assert.equal(book.computed.get('0!B1'), 42);
}

// Several ranges: Ctrl+click adds one; formatting, clearing and the totals take them all.
{
  const editor12 = mountXlsxEditor(container, bytes, { onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const canvas = container.querySelector('.xlsx-canvas');
  const grid = container.querySelector('.xlsx-scroll');
  const mouse = (type, col, row, extra = {}) => canvas.dispatchEvent(new window.MouseEvent(type, { button: 0, bubbles: true, cancelable: true, clientX: 46 + 64 * (col - 1) + 10, clientY: 24 + 20 * (row - 1) + 8, ...extra }));
  const click = (col, row, extra) => { mouse('pointerdown', col, row, extra); mouse('pointerup', col, row, extra); };
  grid.focus();
  click(1, 1);
  click(1, 2, { ctrlKey: true });
  click(2, 1, { metaKey: true });
  assert.equal(container.querySelector('.xlsx-address').textContent, '3 ranges');
  assert.equal(container.querySelector('.xlsx-address').title, 'A1, A2, B1');
  assert.match(container.querySelector('.xlsx-summary').textContent, /Count: 3 {3}Min: 10 {3}Max: 20 {3}Sum: 50/, 'totals take every range, with min and max');
  await new Promise(resolve => requestAnimationFrame(resolve));
  assert.equal(container.querySelectorAll('.xlsx-selection').length, 3, 'each range is drawn');
  [...container.querySelectorAll('.xlsx-toolbar button')].find(button => button.title.startsWith('Bold')).click();
  click(3, 3);
  assert.equal(container.querySelector('.xlsx-address').textContent, 'C3', 'a plain click starts over');
  await editor12.save();
  const xml = strFromU8(unzipSync(saved)['xl/worksheets/sheet1.xml']);
  const styleOf = ref => new RegExp(`<c r="${ref}" s="(\\d+)"`).exec(xml)?.[1];
  assert.ok(styleOf('A1') && styleOf('A1') === styleOf('A2') && styleOf('B1') && styleOf('B1') !== '0', 'bold went to all three');
  editor12.destroy();
}

// Number formats: decimals, currency, percent, a custom code with a preview.
{
  const { changeDecimals } = await import('../web/sheet-formula.js');
  assert.equal(changeDecimals('#,##0.00 "€"', 1), '#,##0.000 "€"');
  assert.equal(changeDecimals('0.0%', -1), '0%');
  assert.equal(changeDecimals('#,##0;[Red]-#,##0', 2), '#,##0.00;[Red]-#,##0.00');
  assert.equal(changeDecimals('yyyy-mm-dd', 1), 'yyyy-mm-dd', 'dates are left alone');
  const editor13 = mountXlsxEditor(container, bytes, {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const live = container.querySelector('.xlsx-live');
  const menu = container.querySelector('.xlsx-menu');
  const tool = title => [...container.querySelectorAll('.xlsx-toolbar button')].find(button => button.title === title);
  grid.focus();
  grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', ctrlKey: true, bubbles: true }));
  tool('More decimal places').click();
  assert.equal(live.textContent, 'A1, 10.0', 'from General, one decimal more than shown');
  tool('More decimal places').click();
  tool('Fewer decimal places').click();
  assert.equal(live.textContent, 'A1, 10.0');
  tool('Currency').click();
  [...menu.querySelectorAll('button')].find(button => button.textContent.startsWith('Dollar')).click();
  assert.equal(live.textContent, 'A1, $10.00');
  tool('Percent').click();
  assert.equal(live.textContent, 'A1, 1000%');
  const select = container.querySelector('.xlsx-toolbar select[aria-label="Number format"]');
  select.value = 'custom';
  select.dispatchEvent(new Event('change'));
  const code = menu.querySelector('.xlsx-format-code');
  assert.equal(code.value, '0%', 'the custom panel starts from the format the cell has');
  code.value = '0.0 "kg"';
  code.dispatchEvent(new Event('input'));
  assert.equal(menu.querySelector('.xlsx-format-preview').textContent, '10 shows as: 10.0 kg', 'with a preview');
  code.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  assert.equal(live.textContent, 'A1, 10.0 kg');
  editor13.destroy();
}

// Errors are explained, with the cell they come from.
{
  const editor14 = mountXlsxEditor(container, bytes, {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const input = container.querySelector('.xlsx-cell-editor');
  const tip = container.querySelector('.xlsx-error-tip');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const go = (col, row) => { key(grid, 'Home', { ctrlKey: true }); for (let i = 1; i < row; i++) key(grid, 'ArrowDown'); for (let i = 1; i < col; i++) key(grid, 'ArrowRight'); };
  const enter = text => { key(grid, text[0]); input.value = text; input.dispatchEvent(new Event('input')); key(input, 'Enter'); };
  grid.focus();
  go(4, 1); enter('=1/0');
  go(4, 2); enter('=D1*2');
  go(4, 2);
  await new Promise(resolve => requestAnimationFrame(resolve));
  assert.equal(tip.hidden, false);
  assert.equal(tip.textContent, '#DIV/0! Divides by zero, or by an empty cell. It comes from D1.');
  go(1, 1);
  await new Promise(resolve => requestAnimationFrame(resolve));
  assert.equal(tip.hidden, true, 'only errors are explained');
  editor14.destroy();
}

// While typing a formula, the cells it refers to are marked, each reference in its colour.
{
  const editor15 = mountXlsxEditor(container, bytes, {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const input = container.querySelector('.xlsx-cell-editor');
  grid.focus();
  grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', ctrlKey: true, bubbles: true }));
  grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
  grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
  grid.dispatchEvent(new KeyboardEvent('keydown', { key: '=', bubbles: true }));
  input.value = '=SUM(A1:A2)+B1+a1:a2';
  input.dispatchEvent(new Event('input'));
  const boxes = [...container.querySelectorAll('.xlsx-ref-box')];
  assert.equal(boxes.length, 3);
  assert.equal(boxes[0].style.borderColor, boxes[2].style.borderColor, 'the same reference, the same colour');
  assert.notEqual(boxes[0].style.borderColor, boxes[1].style.borderColor);
  assert.equal(boxes[0].style.height, `${20 * 2 + 1}px`, 'over the cells it covers');
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  assert.equal(container.querySelectorAll('.xlsx-ref-box').length, 0, 'gone when the edit ends');
  editor15.destroy();
}

// Zoom: the grid scales, and clicks still land on the cell under the pointer.
{
  const editor16 = mountXlsxEditor(container, bytes, {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  const canvas = container.querySelector('.xlsx-canvas');
  const zoom = container.querySelector('.xlsx-zoom');
  zoom.value = '200';
  zoom.dispatchEvent(new Event('change'));
  assert.equal(canvas.style.zoom, '2');
  const at = (col, row) => ({ clientX: (46 + 64 * (col - 1) + 10) * 2, clientY: (24 + 20 * (row - 1) + 8) * 2 });
  canvas.dispatchEvent(new window.MouseEvent('pointerdown', { button: 0, bubbles: true, cancelable: true, ...at(2, 3) }));
  canvas.dispatchEvent(new window.MouseEvent('pointerup', { button: 0, bubbles: true, cancelable: true, ...at(2, 3) }));
  assert.equal(container.querySelector('.xlsx-address').textContent, 'B3');
  container.querySelector('.xlsx-scroll').dispatchEvent(new window.WheelEvent('wheel', { deltaY: 100, ctrlKey: true, bubbles: true, cancelable: true }));
  assert.equal(zoom.value, '182', 'Ctrl+wheel zooms, the menu showing it');
  assert.equal(canvas.style.zoom, '1.82');
  editor16.destroy();
}

// Edits work out only what depends on them; the results are those of working out everything.
{
  const data = `<worksheet xmlns="${NS}"><sheetData>
<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>A1*2</f></c><c r="C1"><f>B1+A2</f></c><c r="D1"><f>SUM(B1:C1)</f></c><c r="E1"><v>7</v></c><c r="F1"><f>E1</f></c></row>
<row r="2"><c r="A2"><v>10</v></c><c r="B2"><f>D1*A2</f></c></row>
</sheetData></worksheet>`;
  const chain = mountXlsxEditor(container, zipSync(Object.fromEntries(Object.entries({ ...files, 'xl/worksheets/sheet1.xml': data }).map(([name, text]) => [name, strToU8(text)]))), {});
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const input = container.querySelector('.xlsx-cell-editor');
  const live = container.querySelector('.xlsx-live');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const go = (col, row) => { key(grid, 'Home', { ctrlKey: true }); for (let i = 1; i < row; i++) key(grid, 'ArrowDown'); for (let i = 1; i < col; i++) key(grid, 'ArrowRight'); };
  const enter = (col, row, text) => { go(col, row); key(grid, text[0]); input.value = text; input.dispatchEvent(new Event('input')); key(input, 'Enter'); };
  const shown = (col, row) => { go(col, row); return live.textContent.split(', ')[1]; };
  grid.focus();
  assert.deepEqual([shown(2, 1), shown(3, 1), shown(4, 1), shown(2, 2)], ['2', '12', '14', '140']);
  enter(1, 1, '5');
  assert.deepEqual([shown(2, 1), shown(3, 1), shown(4, 1), shown(2, 2)], ['10', '20', '30', '300'], 'a change runs through everything that reads it');
  enter(1, 2, '1');
  assert.deepEqual([shown(3, 1), shown(4, 1), shown(2, 2)], ['11', '21', '21'], 'down every path');
  enter(5, 1, '8');
  assert.equal(shown(6, 1), '8');
  enter(3, 1, '=B1*3');
  assert.deepEqual([shown(4, 1), shown(2, 2)], ['40', '40'], 'a new formula is followed too');
  key(grid, 'z', { ctrlKey: true });
  assert.deepEqual([shown(4, 1), shown(2, 2)], ['21', '21'], 'and undoing it');
  chain.destroy();
}

// Exporting: the sheet as CSV, as it shows, and printing it as a table on its own.
{
  const data = `<worksheet xmlns="${NS}"><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Name, first</t></is></c><c r="B1" t="inlineStr"><is><t>Say "hi"</t></is></c></row>
<row r="2"><c r="A2" s="1"><v>1234.5</v></c><c r="B2"><f>A2*2</f></c></row>
<row r="3" hidden="1"><c r="A3"><v>3</v></c></row>
<row r="4"><c r="A4"><v>4</v></c></row>
</sheetData><mergeCells count="1"><mergeCell ref="A4:B4"/></mergeCells></worksheet>`;
  const blobs = [];
  const created = URL.createObjectURL, revoked = URL.revokeObjectURL;
  URL.createObjectURL = blob => { blobs.push(blob); return 'blob:export'; };
  URL.revokeObjectURL = () => {};
  let downloaded = null;
  const click = window.HTMLAnchorElement.prototype.click;
  window.HTMLAnchorElement.prototype.click = function () { downloaded = this.download; };
  let printed = null;
  window.print = () => { printed = document.querySelector('body > .xlsx-print')?.cloneNode(true); };
  const exporting = mountXlsxEditor(container, zipSync(Object.fromEntries(Object.entries({ ...files, 'xl/worksheets/sheet1.xml': data }).map(([name, text]) => [name, strToU8(text)]))), { readonly: true, name: 'Report.xlsx' });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const exportButton = container.querySelector('button[aria-label="Download as CSV, or print"]');
  assert.ok(exportButton && !exportButton.disabled, 'export works when read only too');
  const pick = label => {
    exportButton.click();
    const item = [...container.querySelectorAll('.xlsx-menu button')].find(button => button.textContent.startsWith(label));
    assert.ok(item, label);
    item.click();
  };
  pick('Download this sheet as CSV');
  assert.equal(downloaded, 'Report.csv');
  const csv = await blobs.at(-1).text();
  assert.equal(csv.replace(/^﻿/, ''), '"Name, first","Say ""hi"""\r\n"1,234.50 €",2469\r\n3,\r\n4,\r\n', 'CSV is the cells as they show, quoted where needed');
  pick('Print');
  assert.ok(printed, 'the page is printed');
  assert.equal(printed.querySelector('h1').textContent, 'Report');
  const rows = [...printed.querySelectorAll('tr')].map(row => [...row.cells].map(cell => cell.textContent));
  assert.deepEqual(rows, [['Name, first', 'Say "hi"'], ['1,234.50 €', '2469'], ['4']], 'hidden rows are left out and merges span');
  assert.equal(printed.querySelectorAll('tr')[2].cells[0].colSpan, 2);
  window.dispatchEvent(new Event('afterprint'));
  assert.equal(document.querySelector('body > .xlsx-print'), null, 'and taken away after');
  assert.ok(!document.body.classList.contains('xlsx-printing'));
  exporting.destroy();
  URL.createObjectURL = created; URL.revokeObjectURL = revoked;
  window.HTMLAnchorElement.prototype.click = click;
}

// Comments and links: added with their parts, taken away with them, and undone.
{
  assert.deepEqual(linkTarget('example.com'), { url: 'https://example.com' });
  assert.deepEqual(linkTarget('me@example.com'), { url: 'mailto:me@example.com' });
  assert.deepEqual(linkTarget("'My sheet'!B2"), { location: "'My sheet'!B2" });
  assert.deepEqual(linkTarget('C3'), { location: 'C3' });
  assert.deepEqual(linkTarget('#Data!A1'), { location: 'Data!A1' });
  const noted = mountXlsxEditor(container, bytes, { author: 'ana', onSave: async data => { saved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const grid = container.querySelector('.xlsx-scroll');
  const menu = container.querySelector('.xlsx-menu');
  const key = (target, name, extra = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...extra }));
  const press = label => [...menu.querySelectorAll('button')].find(item => item.textContent === label).click();
  grid.focus();
  key(grid, 'Home', { ctrlKey: true });
  key(grid, 'F2', { shiftKey: true });
  menu.querySelector('textarea').value = 'Hello';
  press('Save');
  await noted.save();
  let parts = unzipSync(saved);
  assert.match(strFromU8(parts['xl/comments1.xml']), /<author>ana<\/author>.*<comment ref="A1" authorId="0"><text><t xml:space="preserve">Hello<\/t>/s);
  assert.match(strFromU8(parts['xl/drawings/vmlDrawing1.vml']), /<x:Row>0<\/x:Row><x:Column>0<\/x:Column>/);
  assert.match(strFromU8(parts['xl/worksheets/_rels/sheet1.xml.rels']), /Target="\.\.\/comments1\.xml"/);
  assert.match(strFromU8(parts['xl/worksheets/sheet1.xml']), /<legacyDrawing r:id="rId\d"\/><\/worksheet>|<sheetProtection[^>]*\/><legacyDrawing/);
  assert.match(strFromU8(parts['[Content_Types].xml']), /Extension="vml"[\s\S]*PartName="\/xl\/comments1\.xml"/);
  key(grid, 'k', { ctrlKey: true });
  menu.querySelectorAll('input')[0].value = 'example.com';
  press('Apply');
  const linked = async () => { await noted.save(); return strFromU8(unzipSync(saved)['xl/worksheets/sheet1.xml']); };
  assert.match(await linked(), /<hyperlinks><hyperlink ref="A1" r:id="rId\d"\/><\/hyperlinks>/, 'Ctrl+K links the cell');
  assert.match(strFromU8(unzipSync(saved)['xl/worksheets/_rels/sheet1.xml.rels']), /Target="https:\/\/example.com" TargetMode="External"/);
  key(grid, 'z', { ctrlKey: true });
  assert.doesNotMatch(await linked(), /hyperlink/, 'undone');
  key(grid, 'z', { ctrlKey: true });
  await noted.save();
  parts = unzipSync(saved);
  assert.ok(!parts['xl/comments1.xml'] && !parts['xl/drawings/vmlDrawing1.vml'], 'undoing the comment takes its parts away');
  assert.doesNotMatch(strFromU8(parts['xl/worksheets/sheet1.xml']), /legacyDrawing/);
  key(grid, 'y', { ctrlKey: true });
  key(grid, 'F2', { shiftKey: true });
  press('Delete');
  await noted.save();
  parts = unzipSync(saved);
  assert.ok(!parts['xl/comments1.xml'] && !parts['xl/drawings/vmlDrawing1.vml'], 'deleting the last comment takes its parts away');
  assert.doesNotMatch(strFromU8(parts['[Content_Types].xml']), /comments1/);
  noted.destroy();
}

// Validation and conditional rules: cells taken out of a rule split it, its formulas follow its
// first cell, and new rules go first.
{
  const area = text => { const [a, b = a] = text.split(':'); const x = parseRef(a), y = parseRef(b); return { r1: x.row, c1: x.col, r2: y.row, c2: y.col }; };
  assert.equal(sqrefText(subtractArea([area('A1:C3')], area('B2'))), 'A1:C1 A3:C3 A2 C2');
  assert.equal(sqrefText(subtractArea([area('A1:A5'), area('C1')], area('A1:A2'))), 'A3:A5 C1');
  const data = `<worksheet xmlns="${NS}"><sheetData><row r="1"><c r="A1"><v>5</v></c></row></sheetData>
<conditionalFormatting sqref="A1:A5"><cfRule type="expression" dxfId="0" priority="1"><formula>A1&gt;B1</formula></cfRule></conditionalFormatting>
<dataValidations count="1"><dataValidation type="custom" sqref="A1:A5"><formula1>A1&lt;10</formula1></dataValidation></dataValidations><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/></worksheet>`;
  const styles = files['xl/styles.xml'];
  const book = openXlsx(zipSync(Object.fromEntries(Object.entries({ ...files, 'xl/worksheets/sheet1.xml': data, 'xl/styles.xml': styles }).map(([name, text]) => [name, strToU8(text)]))));
  const s = book.sheets[0];
  setValidation(s, [area('A1:A2')], null);
  assert.match(serializeNode(s.root), /<dataValidation type="custom" sqref="A3:A5"><formula1>A3&lt;10<\/formula1>/, 'a rule losing its first cells moves its formula with them');
  setValidation(s, [area('C1:C3')], { type: 'list', f1: '"a,b"', allowBlank: true, dropdown: true });
  assert.match(serializeNode(s.root), /<dataValidations count="2">.*<dataValidation type="list" allowBlank="1" showInputMessage="1" showErrorMessage="1" sqref="C1:C3"><formula1>"a,b"<\/formula1>/s);
  removeConditional(s, { areas: [area('A1')] });
  assert.match(serializeNode(s.root), /<conditionalFormatting sqref="A2:A5"><cfRule type="expression" dxfId="0" priority="1"><formula>A2&gt;B2<\/formula>/);
  addConditionalRule(book, s, [area('B1:B4')], { type: 'containsText', text: 'x"y', look: { fill: '#FFC7CE', bold: true } });
  const text = serializeNode(s.root);
  assert.match(text, /<conditionalFormatting sqref="A2:A5"><cfRule type="expression" dxfId="0" priority="2">/, 'rules there move down in priority');
  assert.match(text, /<conditionalFormatting sqref="B1:B4"><cfRule type="containsText" dxfId="0" priority="1" operator="containsText" text="x&quot;y"><formula>NOT\(ISERROR\(SEARCH\("x""y",B1\)\)\)<\/formula>/);
  assert.ok(text.indexOf('<conditionalFormatting sqref="B1:B4"') < text.indexOf('<dataValidations'), 'in its place among the sheet\'s parts');
  assert.match(serializeNode(book.styles.root), /<dxfs count="1"><dxf><font><b\/><\/font><fill><patternFill><bgColor rgb="FFFFC7CE"\/>/);
  removeConditional(s, { node: conditionalRules(s)[0].node });
  assert.doesNotMatch(serializeNode(s.root), /B1:B4/);
}

// Columns inserted inside a table become table columns, named in the header; deleted ones take
// their table column, and formulas naming it, with them.
{
  const data = `<worksheet xmlns="${NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Qty</t></is></c><c r="C1" t="inlineStr"><is><t>Price</t></is></c></row>
<row r="2"><c r="A2" t="inlineStr"><is><t>Pen</t></is></c><c r="B2"><v>2</v></c><c r="C2"><v>3</v></c><c r="E2"><f>SUM(Sales[Qty])</f></c><c r="F2"><f>SUM(Sales[Price])</f></c></row>
</sheetData><tableParts count="1"><tablePart r:id="rId1"/></tableParts></worksheet>`;
  const table = `<table xmlns="${NS}" id="1" name="Sales" displayName="Sales" ref="A1:C2"><autoFilter ref="A1:C2"><filterColumn colId="2"><filters><filter val="3"/></filters></filterColumn></autoFilter><tableColumns count="3"><tableColumn id="1" name="Item"/><tableColumn id="2" name="Qty"/><tableColumn id="3" name="Price"/></tableColumns><tableStyleInfo name="TableStyleMedium2" showRowStripes="1"/></table>`;
  const book = openXlsx(zipSync(Object.fromEntries(Object.entries({
    ...files, 'xl/worksheets/sheet1.xml': data, 'xl/tables/table1.xml': table,
    'xl/worksheets/_rels/sheet1.xml.rels': '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>',
  }).map(([name, text]) => [name, strToU8(text)]))));
  restructure(book, 0, 'col', 2, 2);
  let tableXml = strFromU8(book.parts['xl/tables/table1.xml']);
  assert.match(tableXml, /ref="A1:E2"/);
  assert.match(tableXml, /<tableColumns count="5"><tableColumn id="1" name="Item"\/><tableColumn id="4" name="Column1"\/><tableColumn id="5" name="Column2"\/><tableColumn id="2" name="Qty"\/>/);
  assert.match(tableXml, /<filterColumn colId="4">/, 'filters move with their columns');
  const sheetXml = serializeNode(book.sheets[0].root);
  assert.match(sheetXml, /<c r="B1" t="inlineStr"><is><t>Column1<\/t><\/is><\/c><c r="C1" t="inlineStr"><is><t>Column2<\/t>/, 'and are named in the header');
  restructure(book, 0, 'col', 4, -1);
  tableXml = strFromU8(book.parts['xl/tables/table1.xml']);
  assert.match(tableXml, /ref="A1:D2".*<tableColumns count="4">.*name="Column2"\/><tableColumn id="3" name="Price"\/>/s, 'a deleted column takes its table column');
  assert.match(serializeNode(book.sheets[0].root), /<f>SUM\(#REF!\)<\/f>.*<f>SUM\(Sales\[Price\]\)<\/f>/s, 'and formulas naming it');
  assert.throws(() => restructure(book, 0, 'col', 1, -4), /every column of Sales/);
}

// Text with formatting inside a cell (part bold, part red) keeps it when the text is edited.
{
  const rich = `<worksheet xmlns="${NS}"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><r><t>plain </t></r><r><rPr><color rgb="FFFF0000"/></rPr><t>red</t></r></is></c><c r="C1" t="s"><v>0</v></c></row></sheetData></worksheet>`;
  const strings = `<sst xmlns="${NS}" count="2" uniqueCount="1"><si><r><rPr><b/><sz val="11"/></rPr><t>Bold</t></r><r><t xml:space="preserve"> and plain</t></r><phoneticPr fontId="1"/></si></sst>`;
  const richBytes = zipSync(Object.fromEntries(Object.entries({ ...files, 'xl/worksheets/sheet1.xml': rich, 'xl/sharedStrings.xml': strings }).map(([name, text]) => [name, strToU8(text)])));
  let richSaved = null;
  const editorRich = mountXlsxEditor(container, richBytes, { onSave: async data => { richSaved = data; } });
  await new Promise(resolve => requestAnimationFrame(resolve));
  const richGrid = container.querySelector('.xlsx-scroll');
  const enter = (keys, value) => {
    richGrid.focus();
    richGrid.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', ctrlKey: true, bubbles: true }));
    for (const key of keys) richGrid.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
    richGrid.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true }));
    const field = container.querySelector('.xlsx-cell-editor');
    field.value = value;
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  };
  enter([], 'Bolder and plain text');
  enter(['ArrowRight'], 'plain red!');
  enter(['ArrowRight', 'ArrowRight'], 'All new');
  await editorRich.save();
  const richXml = strFromU8(unzipSync(richSaved)['xl/worksheets/sheet1.xml']);
  const cellXml = ref => richXml.match(new RegExp(`<c r="${ref}"[^>]*>.*?</c>`))?.[0] ?? '';
  assert.match(cellXml('A1'), /<is><r><rPr><b\/><sz val="11"\/><\/rPr><t>Bolder<\/t><\/r><r><t xml:space="preserve"> and plain text<\/t><\/r><\/is>/, `the bold stays bold, and grows: ${cellXml('A1')}`);
  assert.match(cellXml('B1'), /<is><r><t xml:space="preserve">plain <\/t><\/r><r><rPr><color rgb="FFFF0000"\/><\/rPr><t>red!<\/t><\/r><\/is>/, cellXml('B1'));
  assert.match(cellXml('C1'), /<is><r><rPr><b\/><sz val="11"\/><\/rPr><t>All new<\/t><\/r><\/is>/, `all of it changed: the first run's look: ${cellXml('C1')}`);
  editorRich.destroy();
}

// Rows and columns go in and out of sheets with pivot tables and threaded comments: the pivot
// table's place and its data's range move, and threaded comments move with their cells.
{
  const REL = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
  const TC = 'http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments';
  const rels = items => `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${items}</Relationships>`;
  const book = openXlsx(zipSync(Object.fromEntries(Object.entries({
    ...files,
    'xl/workbook.xml': `<workbook xmlns="${NS}" xmlns:r="${REL}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Report" sheetId="2" r:id="rId2"/></sheets><pivotCaches><pivotCache cacheId="1" r:id="rId3"/></pivotCaches></workbook>`,
    'xl/_rels/workbook.xml.rels': rels(`<Relationship Id="rId1" Type="${REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="${REL}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="${REL}/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition1.xml"/>`),
    'xl/worksheets/sheet1.xml': `<worksheet xmlns="${NS}"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Qty</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Pen</t></is></c><c r="B2"><v>2</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>Ink</t></is></c><c r="B3"><v>5</v></c></row></sheetData></worksheet>`,
    'xl/worksheets/sheet2.xml': `<worksheet xmlns="${NS}"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Report</t></is></c></row><row r="2"><c r="D2"><v>1</v></c></row></sheetData></worksheet>`,
    'xl/worksheets/_rels/sheet2.xml.rels': rels(`<Relationship Id="rId1" Type="${REL}/pivotTable" Target="../pivotTables/pivotTable1.xml"/><Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>`),
    'xl/pivotTables/pivotTable1.xml': `<pivotTableDefinition xmlns="${NS}" name="Sales" cacheId="1"><location ref="A3:B6" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/></pivotTableDefinition>`,
    'xl/pivotCache/pivotCacheDefinition1.xml': `<pivotCacheDefinition xmlns="${NS}" xmlns:r="${REL}" r:id="rId1"><cacheSource type="worksheet"><worksheetSource ref="A1:B3" sheet="Data"/></cacheSource></pivotCacheDefinition>`,
    'xl/threadedComments/threadedComment1.xml': `<ThreadedComments xmlns="${TC}"><threadedComment ref="D2" id="{1}"><text>Check</text></threadedComment><threadedComment ref="D2" id="{2}" parentId="{1}"><text>Done</text></threadedComment><threadedComment ref="A8" id="{3}"><text>Below</text></threadedComment></ThreadedComments>`,
  }).map(([name, text]) => [name, strToU8(text)]))));
  const part = name => strFromU8(book.parts[name]);
  assert.equal(structureBlocked(book, book.sheets[1]), null, 'no longer refused');
  // Rows above the pivot table move it down; columns before it move it right.
  restructure(book, 1, 'row', 2, 1);
  assert.match(part('xl/pivotTables/pivotTable1.xml'), /<location ref="A4:B7"/);
  assert.match(part('xl/threadedComments/threadedComment1.xml'), /ref="D3" id="\{1\}".*ref="D3" id="\{2\}".*ref="A9"/s);
  restructure(book, 1, 'col', 1, 1);
  assert.match(part('xl/pivotTables/pivotTable1.xml'), /<location ref="B4:C7"/);
  assert.match(part('xl/threadedComments/threadedComment1.xml'), /ref="E3".*ref="E3".*ref="B9"/s);
  // Not through the pivot table, which Excel does not allow either.
  assert.throws(() => restructure(book, 1, 'row', 5, 1), /pivot table Sales/);
  assert.throws(() => restructure(book, 1, 'col', 3, -1), /pivot table Sales/);
  // A row deleted with a comment's cell takes the comment and its replies.
  restructure(book, 1, 'row', 3, -1);
  assert.doesNotMatch(part('xl/threadedComments/threadedComment1.xml'), /Check|Done/);
  assert.match(part('xl/threadedComments/threadedComment1.xml'), /ref="B8"/);
  assert.match(part('xl/pivotTables/pivotTable1.xml'), /<location ref="B3:C6"/);
  // Rows put in the pivot table's data make its range bigger, and it is read again on opening.
  restructure(book, 0, 'row', 3, 2);
  assert.match(part('xl/pivotCache/pivotCacheDefinition1.xml'), /<worksheetSource ref="A1:B5" sheet="Data"\/>/);
  assert.match(part('xl/pivotCache/pivotCacheDefinition1.xml'), /refreshOnLoad="1"/);
}

const readonly = mountXlsxEditor(container, bytes, { readonly: true });
assert.equal(container.querySelector('.office-save'), null);
readonly.destroy();
console.log('XLSX display, editing, recalculation, undo/redo, and package tests passed.');
