class GuideList {
  constructor({element, props}) {
    this.frame = element.ownerDocument.createElement('iframe');
    this.frame.title = 'Embedded safe area';
    this.frame.setAttribute('sandbox', 'allow-scripts');
    this.frame.style.cssText = 'width:100%;height:100%;border:0;display:block';
    this.setProps(props);
    element.append(this.frame);
  }

  setProps({page}) {
    if (this.frame.srcdoc !== page) this.frame.srcdoc = page;
  }

  destroy() {
    this.frame.remove();
  }
}

export const roster = {'guide-list': {view: GuideList}};
