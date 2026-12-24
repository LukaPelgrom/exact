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

class GuideSegments {
  constructor({element, props, events}) {
    this.select = element.ownerDocument.createElement('select');
    this.select.setAttribute('aria-label', 'View');
    for (const name of ['List', 'Summary']) this.select.add(new Option(name));
    this.select.onchange = () => events.emit('picked', this.select.selectedIndex === 1);
    this.setProps(props);
    element.append(this.select);
  }
  setProps({summary}) { this.select.selectedIndex = summary ? 1 : 0; }
  destroy() { this.select.remove(); }
}

class GuideSearch {
  constructor({element, props}) {
    this.input = element.ownerDocument.createElement('input');
    this.input.type = 'search';
    this.setProps(props);
    element.append(this.input);
  }
  setProps({prompt}) { this.input.placeholder = prompt; }
  destroy() { this.input.remove(); }
}

export const roster = {
  'guide-list': {view: GuideList},
  'guide-segments': {view: GuideSegments},
  'guide-search': {view: GuideSearch},
};
