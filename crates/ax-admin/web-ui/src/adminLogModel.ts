// What the Admin log page knows without React (P13 decision 9): AX
// administrative actions of this project from `ax_admin` `log`, apart from the
// operational Call log. P13-R05 fixes the tool and action; P13-R08 fills in
// how the rows are read and paged.

/** The tool the Admin log and Governance pages read. */
export const ADMIN_TOOL = 'ax_admin';

/** The arguments of the first page of the log. */
export const ADMIN_LOG_ARGS: Readonly<Record<string, unknown>> = { action: 'log' };
