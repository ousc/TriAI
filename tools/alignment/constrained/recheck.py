"""Reject unsupported strong role mismatches independently of generation."""
import json
from pathlib import Path
task=json.loads(Path('task.json').read_text())
out=json.loads(Path('response.json').read_text())
choice=json.loads(out['text'])
decision={'hints':0,'facts':0,'requests':0,'status':'abstained'}
if choice is not None:
    left=task['evidence']['duty']['duty']['roles'][choice['role']]
    right=task['evidence']['point']['point']['operands'][choice['operand']]
    decision.update(role=left,operand=right,status='insufficient_evidence')
    if (left['kind']=='subject' and right['kind']=='constant'
            and right['span']['text'].casefold()!=left['span']['text'].casefold()):
        decision.update(status='rejected',reason='subject_to_distinct_literal_without_alias_evidence')
print(json.dumps(decision,ensure_ascii=False,sort_keys=True))
