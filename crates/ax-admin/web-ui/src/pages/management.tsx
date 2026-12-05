/** What the environment is told before each index-changing tool runs. */
export const CHANGING_TOOLS: Readonly<Record<string, string>> = {
  ax_sync: 'Re-indexes the files that changed. Agents may get slower answers while it runs.',
  ax_index: 'Rebuilding clears the index first. Agents get incomplete answers until it finishes.',
  ax_policy_index: "Reads rules and skills from the project's policy files into the environment, replacing what it holds.",
};
