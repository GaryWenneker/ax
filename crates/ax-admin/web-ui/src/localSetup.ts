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

/** A configuration for one project with built-in sign-in and one admin API key. */
export function configTemplate(): string {
  return JSON.stringify(
    {
      public_url: 'https://ax.example.com',
      oauth: {
        built_in: true,
        issuer: 'https://ax.example.com/oauth',
        jwks_uri: 'https://ax.example.com/oauth/jwks',
      },
      projects: [
        { id: 'my-project', root: '/absolute/path/to/my-project', subjects: ['owner'] },
      ],
      api_keys: [
        { id: 'ax-admin', sha256: 'PASTE_THE_SHA256_FROM_STEP_2', projects: ['my-project'], write: true, admin: true },
      ],
    },
    null,
    2,
  );
}

export function setupSteps(): SetupStep[] {
  return [
    {
      title: '1. Index the project',
      text: 'Run this in the project folder. The server only serves projects that have been initialised.',
      code: [{ label: 'Terminal', value: 'ax init . && ax index .', shell: true }],
    },
    {
      title: '2. Create an API key',
      text: 'This prints a new key and its SHA-256 hash. Keep the key for step 5; only the hash goes into the configuration.',
      code: [
        {
          label: 'macOS / Linux',
          value: `KEY=$(openssl rand -hex 32); echo "API key: $KEY"; echo "sha256:  $(printf '%s' "$KEY" | shasum -a 256 | cut -d' ' -f1)"`,
        },
        {
          label: 'Windows PowerShell',
          value:
            "$b = New-Object byte[] 32; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b); $k = -join ($b | % { $_.ToString('x2') }); \"API key: $k\"; \"sha256:  \" + (-join ([Security.Cryptography.SHA256]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes($k)) | % { $_.ToString('x2') }))",
        },
      ],
    },
    {
      title: '3. Write the configuration',
      text: `Save this as ${CONFIG_PATH}. Set the project root and paste the hash. For use on this computer only, public_url can stay as it is; to reach the server from elsewhere, put the HTTPS address of your tunnel or proxy there and in both oauth addresses.`,
      code: [{ label: CONFIG_PATH, value: configTemplate() }],
    },
    {
      title: '4. Start the server',
      text: `A fixed port keeps the address of a saved connection the same. Once it has run, a stopped server can be started again from this screen.`,
      code: [
        { label: 'macOS / Linux', value: `ax mcp remote serve --config ${CONFIG_PATH} --port ${DEFAULT_PORT}`, shell: true },
        { label: 'Windows PowerShell', value: `ax mcp remote serve --config "$HOME\\.ax\\remote-mcp.json" --port ${DEFAULT_PORT}` },
      ],
    },
    {
      title: '5. Connect',
      text: 'The server appears under "On this computer". Choose Use (or Start when it is stopped), paste the API key from step 2 and select Connect.',
      code: [],
    },
  ];
}
