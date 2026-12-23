// A screen that stops while it draws takes only itself down. Without this, one error emptied the whole window: React
// takes away everything above an error that nothing catches, so the person saw a black window with no word and no way
// on. Measured in a headless build, 22 Dec 2026. The top bar stays, the screen says so, and it can be opened again.
import { Component, ErrorInfo, Fragment, ReactNode } from 'react';
import { B2, Note } from './index';

type Props = {
  children: ReactNode;
  /** the address: another one clears an error held, and only an error (a screen on two addresses, like the indicator
   *  wall under its settings sheet, keeps what it holds) */
  at?: string;
  /** the whole window, not one screen: it starts again */
  whole?: boolean;
};

export class Fault extends Component<Props, { error: Error | null; round: number }> {
  state = { error: null as Error | null, round: 0 };
  static getDerivedStateFromError(error: Error) { return { error }; }
  componentDidUpdate(was: Props) { if (was.at !== this.props.at && this.state.error) this.setState((s) => ({ error: null, round: s.round + 1 })); }
  componentDidCatch(error: Error, info: ErrorInfo) { console.error(this.props.whole ? 'Truefill stopped' : 'a screen stopped', error, info.componentStack); }
  render() {
    const { error, round } = this.state;
    if (!error) return <Fragment key={round}>{this.props.children}</Fragment>;
    const said = String(error?.message || error).slice(0, 240);
    const note = (
      // a screen that stops changes no file: what is on this Mac is as it was
      <Note title={this.props.whole ? 'Truefill stopped working' : 'This screen stopped working'} tone="dn"
        action={this.props.whole
          ? <B2 kind="main" onClick={() => location.reload()}>Start again</B2>
          : <B2 kind="main" onClick={() => this.setState({ error: null, round: round + 1 })}>Open it again</B2>}>
        Your bots and saved tests are as they were.
        <div style={{ marginTop: 8, fontSize: 11.5, color: 'var(--mid)', wordBreak: 'break-word' }}>It said: {said}</div>
      </Note>
    );
    return this.props.whole ? <div style={{ height: '100%', display: 'flex' }}>{note}</div> : note;
  }
}
