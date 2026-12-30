"""Join same-checker results for display only. Do not pool scores across runs."""
import json
import sys
from pathlib import Path

def main(runs):
    headers = ['断言'] + [p.name for p in runs] + ['本轮说明']
    data = {}
    for root in runs:
        report = json.loads((root/'report.json').read_bytes())
        diagnosis = json.loads((root/'diagnosis.json').read_bytes())
        assert diagnosis['release'] == report['run']
        assert not data or data.keys() == report['checks'].keys()
        for item,check in report['checks'].items():
            gap = diagnosis['failures'].get(item,{})
            data.setdefault(item,[]).append((gap.get('first_failure',check['status']),gap.get('why',check['reason'])))
    print('# 逐项复核\n')
    print('通过项显示 pass。失分项按首次可见断点归类，按原始得分保留未决和退化。\n')
    print(' | '.join(headers))
    print(' | '.join(['---']*len(headers)))
    for item,rows in sorted(data.items()):
        print(' | '.join([item,*[v for v,_ in rows],rows[-1][1].replace('|','／').replace('\n',' ')]))

if __name__=='__main__':
    main([Path(p) for p in sys.argv[1:]])
