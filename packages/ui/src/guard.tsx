import { Component, type ReactNode } from "react";

/**
 * When a part of the page can't be drawn, the other parts stay. That can be a fault in ADE, or an answer of another
 * server that makes no sense. When `shows` changes, it tries again.
 */
export class Guard extends Component<{ children: ReactNode; shows?: unknown; /** For a part that covers the page: what is there in its place. */ instead?: ReactNode }, { broken: boolean }> {
  override state = { broken: false };

  static getDerivedStateFromError() {
    return { broken: true };
  }

  override componentDidUpdate(before: { shows?: unknown }) {
    if (this.state.broken && before.shows !== this.props.shows) this.setState({ broken: false });
  }

  override render(): ReactNode {
    if (!this.state.broken) return this.props.children;
    if (this.props.instead !== undefined) return this.props.instead;
    return (
      <div className="broken-part" role="alert" data-testid="broken-part">
        <p>ADE can't show this part</p>
        <button type="button" className="secondary" onClick={() => this.setState({ broken: false })}>Try again</button>
      </div>
    );
  }
}
