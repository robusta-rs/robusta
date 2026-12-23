// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/.github/scripts/check-changes.mts

/**
 * Generic change detection script for CI jobs.
 *
 * Checks if changes affect specified crates or their transitive dependencies.
 *   node check-changes.mts --packages robusta_coverage --paths tasks/coverage/
 */

import { getChangedFiles } from "./get-changed-files.mts";
import { checkFilesAffectCrates, getCrateDependencies, getErrorMessage } from "./utils.mts";

interface Options {
  packages: string[];
  paths: string[];
}

/**
 * Parse CLI arguments into structured options.
 */
function parseArgs(): Options {
  const args = process.argv.slice(2);
  const result: Options = { packages: [], paths: [] };

  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (arg === "--packages" && args[i + 1]) {
      result.packages = args[++i].split(",").filter(Boolean);
    } else if (arg === "--paths" && args[i + 1]) {
      result.paths = args[++i].split(",").filter(Boolean);
    }
  }

  return result;
}

/**
 * Run if changes affect any of the specified crates (+ transitive deps) or paths.
 * @param packages - Root crate names
 * @param paths - Additional trigger paths
 */
function shouldRun(changedFiles: string[] | null, packages: string[], paths: string[]): boolean {
  if (changedFiles === null) {
    console.error("No changed files list (manual trigger or error) - will run");
    return true;
  }

  if (changedFiles.length === 0) {
    console.error("No files changed - will skip");
    return false;
  }

  // Check additional trigger paths first (no cargo tree needed)
  for (const file of changedFiles) {
    for (const p of paths) {
      if (file.startsWith(p)) {
        console.error(`File ${file} matches trigger path ${p} - will run`);
        return true;
      }
    }
  }

  // Dependency or toolchain updates can change any crate's behavior — always run.
  if (
    changedFiles.some(
      (file) => file === "Cargo.lock" || file === "rust-toolchain.toml" || file === "Cargo.toml",
    )
  ) {
    console.error("Cargo.lock or rust-toolchain.toml changed - will run");
    return true;
  }

  // If no changed files are in crates/, cargo tree check cannot match — skip it
  if (!changedFiles.some((file) => file.startsWith("crates/"))) {
    console.error("No files changed in crates/ - will skip");
    return false;
  }

  // Resolve transitive dependencies via cargo tree
  let allCrates: string[];
  try {
    const deps: string[] = getCrateDependencies(packages);
    allCrates = [...packages, ...deps];
    console.error(`Checking crates (${allCrates.length}): ${allCrates.join(", ")}`);
  } catch (error) {
    console.error(`cargo tree failed: ${getErrorMessage(error)} - will run as fallback`);
    return true;
  }

  if (allCrates.length === 0) {
    console.error("Warning: No crates resolved - will run as fallback");
    return true;
  }

  return checkFilesAffectCrates(changedFiles, allCrates);
}

async function main(): Promise<void> {
  try {
    const opts = parseArgs();

    if (opts.packages.length === 0) {
      console.error("Error: must specify --packages");
      console.log("true");
      process.exit(0);
    }

    const changedFiles: string[] | null = await getChangedFiles();

    const run = shouldRun(changedFiles, opts.packages, opts.paths);

    console.log(run ? "true" : "false");

    if (run) {
      console.error("::notice title=Change detection::Will run this job");
    } else {
      console.error("::notice title=Change detection::Will skip this job");
    }

    process.exit(0);
  } catch (error) {
    console.error("Error in change detection:", error);
    // On error, run as a fallback
    console.log("true");
    console.error("::warning title=Change detection error::Error occurred, running as fallback");
    process.exit(0);
  }
}

void main();
