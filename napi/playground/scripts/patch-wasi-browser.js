// Copied from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/napi/playground/scripts/patch-wasi-browser.js

import { join as pathJoin } from "node:path";

import { disableReusedWorkers } from "../../disable-reused-workers.mjs";

disableReusedWorkers(pathJoin(import.meta.dirname, "../playground.wasi-browser.js"));
