// Loads the settings window's own files for the tests: compiled as they are in `src`, with
// what they import from each other; styles and pictures are left out.
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');
const React = require('react');
const { renderToStaticMarkup } = require('react-dom/server');

const root = path.join(__dirname, '../src');
const loaded = new Map();

function load(file) {
  const full = path.resolve(root, file);
  if (loaded.has(full)) return loaded.get(full);
  const exports = {};
  loaded.set(full, exports);
  const { outputText } = ts.transpileModule(fs.readFileSync(full, 'utf8'), {
    compilerOptions: { jsx: ts.JsxEmit.ReactJSX, module: ts.ModuleKind.CommonJS, esModuleInterop: true },
  });
  const local = (name) => {
    if (!name.startsWith('.')) return require(name);
    const target = path.resolve(path.dirname(full), name);
    if (/\.(css|png)$/.test(name)) return '';
    if (name.endsWith('.json')) return require(target);
    return load(['.tsx', '.ts'].map((ending) => target + ending).find((candidate) => fs.existsSync(candidate)));
  };
  new Function('require', 'exports', outputText)(local, exports);
  return exports;
}

/** The HTML of a component's first picture (effects do not run, so nothing is asked of the app). */
const render = (component, props, ...children) =>
  renderToStaticMarkup(React.createElement(component, props, ...children));

module.exports = { load, render, root };
