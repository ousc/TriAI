import {Button as UiButton} from '../../components/ui/Button'
import { Component, type ReactNode } from 'react'
import { diagnose } from '../../api/diagnostics'
import { Notice } from '../Controls'

type State = {failed:boolean}
export class PageBoundary extends Component<{children:ReactNode},State> {
  state:State={failed:false}
  static getDerivedStateFromError():State {return {failed:true}}
  componentDidCatch(error:unknown) {
    diagnose(error)
  }
  render() {
    if (!this.state.failed) return this.props.children
    return <div className="workspace-content">
      <Notice tone="error">页面加载失败。</Notice>
      <UiButton aria-label="重新加载页面" onClick={()=>this.setState({failed:false})}>重新加载</UiButton>
    </div>
  }
}
