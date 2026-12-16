// The steps to set up, configure and start an Ax remote MCP server on this
// computer, shown on the connect screen and by its information button. Kept
// as data so it can be tested and stays in step with the remote MCP guide.
// Every command is written by `commands.ts` for the shell of the computer
// AX Admin runs on, and the ones that run in the project folder start with a
// `cd` there.
import { ax, folderCommands, type HostInfo, UNKNOWN_HOST } from './commands.ts';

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
export const DEFAULT_PORT = 7081;

/** The folder the commands are for: an environment AX Admin knows, or a placeholder. */
export interface SetupTarget {
  folder: string;
  port: number;
  config?: string | undefined;
}

/** Stands in for the folder when AX Admin knows no environment yet. */
export function placeholderFolder(host: HostInfo): string {
  return host.shell === 'powershell' ? 'C:\\path\\to\\project' : '/path/to/project';
}

/**
 * The commands to get going, shown on the connect screen. `adminPort` is the
 * port this ax-admin answers on, so the command to start it again brings it
 * back at the same address. `target` is the folder the server runs in.
 */
export function quickStart(adminPort: number, host: HostInfo = UNKNOWN_HOST, target?: SetupTarget): QuickCommand[] {
  const port = Number.isInteger(adminPort) && adminPort > 0 && adminPort < 65536 ? adminPort : ADMIN_DEFAULT_PORT;
  const t = target ?? { folder: placeholderFolder(host), port: DEFAULT_PORT };
  const c = folderCommands(host, t.folder, t.port, t.config);
  return [
    {
      label: 'Start the Ax server',
      text: 'The remote MCP server ax-admin connects to, in its project folder. It then appears under "On this computer".',
      value: c.serve,
      shell: true,
    },
    {
      label: 'Create an admin key',
      text: 'Adds the hash of a new key to the configuration and prints the key once. Paste it as the API key.',
      value: c.key,
      shell: true,
    },
    {
      label: 'Start ax-admin',
      text: 'Opens this application again at the same address. Runs from any folder.',
      value: `${host.adminProgram} --port ${port}`,
      shell: true,
    },
  ];
}

export function setupSteps(host: HostInfo = UNKNOWN_HOST, target?: SetupTarget): SetupStep[] {
  const t = target ?? { folder: placeholderFolder(host), port: DEFAULT_PORT };
  const c = folderCommands(host, t.folder, t.port, t.config);
  return [
    {
      title: '1. Index the project',
      text: 'Runs in the project folder. The server only serves projects that have been initialised.',
      code: [{ label: 'Terminal', value: c.index, shell: true }],
    },
    {
      title: '2. Create the configuration and a key',
      text: 'Runs in the same folder. It writes .ax/remote-mcp.json there, with the built-in sign-in and an admin API key, and prints the key once: keep it for step 4. An existing configuration is never replaced; add a key to it with the command under "Create an admin key".',
      code: [{ label: 'Terminal', value: c.init, shell: true }],
    },
    {
      title: '3. Start the server',
      text: 'A fixed port keeps the address of a saved connection the same. Once it has run, a stopped server can be started again from Environments.',
      code: [{ label: 'Terminal', value: c.serve, shell: true }],
    },
    {
      title: '4. Connect',
      text: `The server appears under "On this computer". Choose Use (or Start when it is stopped), paste the API key from step 2 and select Connect. The address is http://127.0.0.1:${t.port}/projects/<project ID>/mcp; init prints it with the project ID. Check the program with ${ax(host, 'version')}.`,
      code: [],
    },
  ];
}
