// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/.github/scripts/utils.mts

/**
 * Common utilities for GitHub Actions scripts
 */

import { execSync } from "node:child_process";

/**
 * Get the message of a thrown value
 * @param error - Thrown value
 * @returns Error message
 */
export function getErrorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Execute a shell command and return the output
 * @param command - Command to execute
 * @returns Command output
 */
function exec(command: string): string {
  try {
    return execSync(command, {
      encoding: "utf-8",
      stdio: ["ignore", "pipe", "ignore"],
      maxBuffer: 16 * 1024 * 1024,
    }).trim();
  } catch (error) {
    console.error(`Error executing command: ${command}`);
    console.error(getErrorMessage(error));
    throw error;
  }
}

/**
 * Get dependencies for one or more crates using cargo tree
 * @param packages - Package names to query
 * @returns Array of dependency crate names (excluding the queried packages)
 */
export function getCrateDependencies(packages: string[]): string[] {
  const packageArgs = packages.map((pkg) => `-p ${pkg}`).join(" ");

  const command = `cargo tree ${packageArgs} -f '{lib}' -e normal --prefix none`;

  const output = exec(command);

  const deps = output
    .split("\n")
    .map((dep) => dep.replace(/\s+\(\*\)$/u, ""))
    .filter((dep) => dep && dep.includes("robusta") && !packages.includes(dep));

  if (deps.length === 0) {
    console.error(`Warning: Could not get dependencies for ${packages.join(", ")}`);
    return [];
  }

  return Array.from(new Set(deps)).sort();
}

/**
 * Check if any changed files affect specified crates
 * @param changedFiles - Array of changed file paths
 * @param crates - Array of crate names to check
 * @returns True if any file affects the specified crates
 */
export function checkFilesAffectCrates(changedFiles: string[], crates: string[]): boolean {
  for (const crate of crates) {
    const cratePath = `crates/${crate}/`;
    if (changedFiles.some((file) => file.startsWith(cratePath))) {
      console.error(`File affects crate ${crate}`);
      return true;
    }
  }

  return false;
}
