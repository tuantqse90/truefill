// A screen that stops while it draws takes only itself down. Without this, one error emptied the whole window: React
// takes away everything above an error that nothing catches, so the person saw a black window with no word and no way
// on. Measured in a headless build, 22 Dec 2026. The top bar stays, the screen says so, and it can be opened again.
import { Component, ErrorInfo, Fragment, ReactNode } from 'react';
import ErrorReport from './ErrorReport';
import { B2, Note } from './index';

type Props = {
  children: ReactNode;
  /** the address: another one clears an error held, and only an error (a screen on two addresses, like the indicator
   *  wall under its settings sheet, keeps what it holds) */
  at?: string;
  /** the whole window, not one screen: it starts again */
  whole?: boolean;
};

/** `report`: whether the text for us is open, or was thrown away. It is written when the person asks for it. `text`: that text as the
 *  person left it, kept while the box is closed; another error starts a new one. */
type State = { error: Error | null; round: number; at: number; report: 'no' | 'open' | 'deleted'; text: string | null };

export class Fault extends Component<Props, State> {
  state: State = { error: null, round: 0, at: 0, report: 'no', text: null };
  static getDerivedStateFromError(error: unknown): Partial<State> { return { error: error instanceof Error ? error : new Error(String(error)), at: Date.now(), report: 'no', text: null }; }
  componentDidUpdate(was: Props) { if (was.at !== this.props.at && this.state.error) this.setState((s) => ({ error: null, round: s.round + 1 })); }
  componentDidCatch(error: Error, info: ErrorInfo) { console.error(this.props.whole ? 'Truefill stopped' : 'a screen stopped', error, info.componentStack); }
  render() {
    const { error, round, at, report, text } = this.state;
    if (!error) return <Fragment key={round}>{this.props.children}</Fragment>;
    const said = String(error?.message || error).slice(0, 240);
    const read = report === 'deleted' ? null : <B2 onClick={() => this.setState({ report: 'open' })}>Read the report</B2>;
    const note = (
      // a screen that stops changes no file: what is on this Mac is as it was
      <Note title={this.props.whole ? 'Truefill stopped working' : 'This screen stopped working'} tone="dn"
        action={<>{this.props.whole
          ? <B2 kind="main" onClick={() => location.reload()}>Start again</B2>
          : <B2 kind="main" onClick={() => this.setState({ error: null, round: round + 1 })}>Open it again</B2>}{read}</>}>
        Your bots and saved tests are as they were.
        <div style={{ marginTop: 8, fontSize: 11.5, color: 'var(--mid)', wordBreak: 'break-word' }}>It said: {said}</div>
      </Note>
    );
    const sheet = report === 'open' ? <ErrorReport error={error} whole={!!this.props.whole} at={at} text={text} onText={(t) => this.setState({ text: t })} onClose={() => this.setState({ report: 'no' })} onDelete={() => this.setState({ report: 'deleted', text: null })} /> : null;
    return <>{this.props.whole ? <div style={{ height: '100%', display: 'flex' }}>{note}</div> : note}{sheet}</>;
  }
}
