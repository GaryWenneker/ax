// The steps to set up, configure and start an Ax remote MCP server on this
// computer, shown by the information button on the connection form. Kept as
// data so it can be tested and stays in step with the remote MCP guide.

export interface SetupStep {
  title: string;
  text: string;
  /** Text to copy. Each variant gets its own copy button. */
  code: SetupCode[];
}

export interface SetupCode {
  label: string;
  value: string;
  /** A shell command: shown with the program name and its flags in colour. */
  shell?: boolean;
}

/** One command of the quick start on the connect screen. */
export interface QuickCommand extends SetupCode {
  text: string;
}

/** The port ax-admin uses when none is given. */
export const ADMIN_DEFAULT_PORT = 7080;

/**
 * The commands to get going, shown on the connect screen for a computer where
 * Ax is already set up. `adminPort` is the port this ax-admin answers on, so
 * the command to start it again brings it back at the same address.
 */
export function quickStart(adminPort: number): QuickCommand[] {
  const port = Number.isInteger(adminPort) && adminPort > 0 && adminPort < 65536 ? adminPort : ADMIN_DEFAULT_PORT;
  return [
    {
      label: 'Start the Ax server',
      text: 'The remote MCP server ax-admin connects to. It then appears under "On this computer".',
      value: `ax mcp remote serve --config ${CONFIG_PATH} --port ${DEFAULT_PORT}`,
      shell: true,
    },
    {
      label: 'Create an admin key',
      text: 'Adds the hash of a new key to the configuration and prints the key once. Paste it as the API key.',
      value: `ax mcp remote key --config ${CONFIG_PATH}`,
      shell: true,
    },
    {
      label: 'Start ax-admin',
      text: 'Opens this application again at the same address.',
      value: `ax-admin --port ${port}`,
      shell: true,
    },
  ];
}

export const CONFIG_PATH = '~/.ax/remote-mcp.json';
export const DEFAULT_PORT = 7081;

/** The configuration path in Windows PowerShell, where `~` is not expanded for ax. */
export const CONFIG_PATH_WINDOWS = '"$HOME\\.ax\\remote-mcp.json"';

export function setupSteps(): SetupStep[] {
  return [
    {
      title: '1. Index the project',
      text: 'Run this in the project folder. The server only serves projects that have been initialised.',
      code: [{ label: 'Terminal', value: 'ax init . && ax index .', shell: true }],
    },
    {
      title: '2. Create the configuration and a key',
      text: `Run this in the same folder. It writes ${CONFIG_PATH} for this project, with the built-in sign-in and an admin API key, and prints the key once: keep it for step 4. An existing configuration is never replaced; add a key to it with ax mcp remote key --config ${CONFIG_PATH}.`,
      code: [
        { label: 'macOS / Linux', value: `ax mcp remote init --config ${CONFIG_PATH}`, shell: true },
        { label: 'Windows PowerShell', value: `ax mcp remote init --config ${CONFIG_PATH_WINDOWS}`, shell: true },
      ],
    },
    {
      title: '3. Start the server',
      text: 'A fixed port keeps the address of a saved connection the same. Once it has run, a stopped server can be started again from this screen.',
      code: [
        { label: 'macOS / Linux', value: `ax mcp remote serve --config ${CONFIG_PATH} --port ${DEFAULT_PORT}`, shell: true },
        { label: 'Windows PowerShell', value: `ax mcp remote serve --config ${CONFIG_PATH_WINDOWS} --port ${DEFAULT_PORT}`, shell: true },
      ],
    },
    {
      title: '4. Connect',
      text: `The server appears under "On this computer". Choose Use (or Start when it is stopped), paste the API key from step 2 and select Connect. The address is http://127.0.0.1:${DEFAULT_PORT}/projects/<project ID>/mcp; init prints it with the project ID.`,
      code: [],
    },
  ];
}
