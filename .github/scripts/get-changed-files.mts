// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/.github/scripts/get-changed-files.mts

/**
 * Get changed files from GitHub events (pull request or push).
 * This module provides a reusable function for detecting changed files.
 */

import fs from "node:fs";
import https from "node:https";
import process from "node:process";
import { getErrorMessage } from "./utils.mts";

interface GitHubFile {
  filename: string;
}

interface GitHubFilesResponse {
  files?: GitHubFile[];
}

/**
 * Make a GitHub API request
 * @param path - API path
 * @returns API response
 */
function githubApi<T>(path: string): Promise<T> {
  return new Promise((resolve, reject) => {
    const headers: Record<string, string> = {
      "User-Agent": "robusta-changed-files",
      Accept: "application/vnd.github.v3+json",
    };

    // Add authorization if token is available
    const token = process.env.GITHUB_TOKEN;
    if (token) {
      headers["Authorization"] = `token ${token}`;
    }

    const options: https.RequestOptions = {
      hostname: "api.github.com",
      path,
      headers,
    };

    https
      .get(options, (res) => {
        let data = "";
        res.on("data", (chunk: Buffer) => (data += chunk));
        res.on("end", () => {
          if (res.statusCode === 200) {
            resolve(JSON.parse(data) as T);
          } else {
            reject(new Error(`GitHub API error: ${res.statusCode} ${data}`));
          }
        });
      })
      .on("error", reject);
  });
}

/**
 * Get all changed files for a PR, paginating through all pages
 * @param repository - Repository name (owner/repo)
 * @param prNumber - Pull request number
 * @returns Array of changed file paths
 */
async function getPrChangedFiles(repository: string, prNumber: string): Promise<string[]> {
  const perPage = 100;
  const files: string[] = [];
  let page = 1;
  let prFiles: GitHubFile[];
  do {
    prFiles = await githubApi<GitHubFile[]>(
      `/repos/${repository}/pulls/${prNumber}/files?per_page=${perPage}&page=${page}`,
    );
    for (const f of prFiles) {
      files.push(f.filename);
    }
    page++;
  } while (prFiles.length >= perPage);
  return files;
}

/**
 * For a push, get the commit the branch pointed to before the push.
 *
 * A push can add several commits.
 * Comparing with this commit finds the changes in all of them, not just the last one.
 *
 * @returns Commit SHA, or `null` if not available
 */
function getPushBefore(): string | null {
  const eventPath = process.env.GITHUB_EVENT_PATH;
  if (!eventPath) return null;
  const { before } = JSON.parse(fs.readFileSync(eventPath, "utf8")) as { before?: unknown };
  // `before` is all zeros if the push created the branch
  if (typeof before !== "string" || /^0+$/.test(before)) return null;
  return before;
}

/**
 * Get all files changed between 2 commits (3-dot diff, like a PR's diff)
 * @param repository - Repository name (owner/repo)
 * @param base - Base commit SHA or ref
 * @param head - Head commit SHA
 * @returns Array of changed file paths
 */
async function getComparisonChangedFiles(
  repository: string,
  base: string,
  head: string,
): Promise<string[]> {
  // `compare` API lists at most 300 files. If it hits that limit, the list may be incomplete.
  const MAX_FILES = 300;
  const comparison = await githubApi<GitHubFilesResponse>(
    `/repos/${repository}/compare/${base}...${head}`,
  );
  if (!Array.isArray(comparison.files) || comparison.files.length >= MAX_FILES) {
    throw new Error(`Comparison of ${base}...${head} may not list all changed files`);
  }
  return comparison.files.map((f) => f.filename);
}

/**
 * Get changed files based on the GitHub event type
 * @returns Array of changed file paths, or null to signal "run all"
 */
export async function getChangedFiles(): Promise<string[] | null> {
  const eventName = process.env.GITHUB_EVENT_NAME;
  const repository = process.env.GITHUB_REPOSITORY;
  const sha = process.env.GITHUB_SHA;
  const prNumber = process.env.GITHUB_PR_NUMBER;
  const ref = process.env.GITHUB_REF;

  console.error(`Event: ${eventName}`);
  console.error(`Repository: ${repository}`);
  console.error(`SHA: ${sha}`);
  console.error(`Ref: ${ref}`);

  if (eventName === "workflow_dispatch") {
    console.error("Manual trigger - returning null (run all)");
    return null; // Signal to run all
  }

  let files: string[] = [];

  try {
    if (eventName === "pull_request" && repository && prNumber) {
      // For PR, use GitHub API to get changed files (paginated)
      console.error(`Getting changed files for PR #${prNumber}`);
      files = await getPrChangedFiles(repository, prNumber);
    } else if (eventName === "push" && sha && repository) {
      // A push can add several commits, so compare with where the branch was before the push,
      // not just the last commit with its parent
      const before = getPushBefore();
      if (before === null) {
        console.error("Push has no previous commit - returning null (run all)");
        return null; // Signal to run all
      }
      console.error(`Getting changed files for push ${before}...${sha}`);
      files = await getComparisonChangedFiles(repository, before, sha);
    } else {
      // No valid parameters for API calls
      console.error("Error: Missing required environment variables for GitHub API");
      console.error("Returning null (run all) as fallback");
      return null; // Signal to run all
    }
  } catch (error) {
    console.error(`Error getting changed files via API: ${getErrorMessage(error)}`);
    console.error("Returning null (run all) as fallback");
    return null; // Signal to run all
  }

  console.error(`Changed files (${files.length}):`);
  files.forEach((f) => console.error(`  - ${f}`));

  return files;
}
