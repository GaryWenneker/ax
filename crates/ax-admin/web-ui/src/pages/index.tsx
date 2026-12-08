import type { Tool } from '../api';
import type { PageId } from '../pages';
import { AgentsPage as PolicyAgentsPage } from './agents';
import { CapturePage } from './capture';
import { ArchitecturePage } from './architecture';
import { ExplorePage } from './explore';
import { SearchPage } from './search';
import { SymbolPage } from './symbol';
import { AgentSessionsPage, VaultPage } from './memory';
import { FilesPage } from './files';
import { OfflinePage } from './offline';
import { OperationsPage } from './operations';
import { StatsPage } from './stats';
import { LogsPage } from './logs';
import { UsagePage } from './usage';
import { OverviewPage } from './overview';
import { PolicyPage } from './policy';
import { SettingsPage } from './settings';
import { SpecsPage } from './specs';
import { ToolsPage } from './tools';
import { AuditPage, BudgetsPage, OverviewPage as AgentOverviewPage, RunsPage, VendorsPage, WorkersPage, WorkflowsPage } from './orchestration';
import { EventsPage, SchedulesPage } from './orchestrationScheduling';
import { IntelligencePage } from './intelligence';

export function PageView({ page, tools, pages }: { page: PageId; tools: readonly Tool[]; pages: readonly PageId[] }) {
  switch (page) {
    case 'overview': return <OverviewPage tools={tools} pages={pages} />;
    case 'memory-vault': return <VaultPage tools={tools} pages={pages} />;
    case 'memory-sessions': return <AgentSessionsPage tools={tools} pages={pages} />;
    case 'activity-stats': return <StatsPage tools={tools} />;
    case 'code-search': return <SearchPage />;
    case 'code-symbol': return <SymbolPage tools={tools} />;
    case 'code-explore': return <ExplorePage />;
    case 'code-architecture': return <ArchitecturePage tools={tools} />;
    case 'shared-rules': return <PolicyPage kind="rule" tools={tools} />;
    case 'shared-skills': return <PolicyPage kind="skill" tools={tools} />;
    case 'shared-agents': return <PolicyAgentsPage tools={tools} pages={pages} />;
    case 'policy-specs': return <SpecsPage tools={tools} />;
    case 'shared-capture': return <CapturePage tools={tools} />;
    case 'system-operations': return <OperationsPage tools={tools} />;
    case 'system-offline': return <OfflinePage />;
    case 'system-settings': return <SettingsPage tools={tools} />;
    case 'code-files': return <FilesPage />;
    case 'activity-usage': return <UsagePage tools={tools} />;
    case 'activity-logs': return <LogsPage pages={pages} />;
    case 'intelligence-overview': return <IntelligencePage view="overview" />;
    case 'intelligence-providers': return <IntelligencePage view="providers" />;
    case 'intelligence-models': return <IntelligencePage view="models" />;
    case 'intelligence-credentials': return <IntelligencePage view="credentials" />;
    case 'intelligence-capabilities': return <IntelligencePage view="capabilities" />;
    case 'intelligence-routing': return <IntelligencePage view="routing" />;
    case 'intelligence-policies': return <IntelligencePage view="policies" />;
    case 'intelligence-budgets': return <IntelligencePage view="budgets" />;
    case 'intelligence-usage': return <IntelligencePage view="usage" />;
    case 'intelligence-cache': return <IntelligencePage view="cache" />;
    case 'intelligence-jobs': return <IntelligencePage view="jobs" />;
    case 'intelligence-schedules': return <IntelligencePage view="schedules" />;
    case 'intelligence-evaluations': return <IntelligencePage view="evaluations" />;
    case 'intelligence-learning': return <IntelligencePage view="learning" />;
    case 'intelligence-proposals': return <IntelligencePage view="proposals" />;
    case 'intelligence-audit': return <IntelligencePage view="audit" />;
    case 'intelligence-settings': return <IntelligencePage view="settings" />;
    case 'tools': return <ToolsPage tools={tools} />;
    case 'agent-overview': return <AgentOverviewPage />;
    case 'agent-schedules': return <SchedulesPage />;
    case 'agent-workflows': return <WorkflowsPage />;
    case 'agent-runs': return <RunsPage />;
    case 'agent-workers': return <WorkersPage />;
    case 'agent-vendors': return <VendorsPage />;
    case 'agent-events': return <EventsPage />;
    case 'agent-budgets': return <BudgetsPage />;
    case 'agent-audit': return <AuditPage />;
    default: {
      // A page added to `PageId` must be given a view here.
      const unknown: never = page;
      return unknown;
    }
  }
}
