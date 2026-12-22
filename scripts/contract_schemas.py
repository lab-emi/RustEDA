# SPDX-License-Identifier: Apache-2.0
"""Generate the public structural contracts from the suite's selected Serde records.

Only the declaration forms below are supported. Unknown types or attributes
stop publication. Domain checks and authorization remain in the Rust tools.
"""
from __future__ import annotations

import json
import re

from release_data import DOMAIN, ROOT, local, read, require

DRAFT = 'https://json-schema.org/draft/2020-12/schema'
STRING = {'type':'string'}
UINT = {'type':'integer', 'minimum':0}
NUMBER = {'type':'number'}
BOOL = {'type':'boolean'}
SHA = {'type':'string','pattern':'^[0-9a-f]{64}$'}
FLOW = 'apps/crates/apps/rusteda-flow/src/'
AMS = 'apps/crates/core/rusteda-ams-contract/src/'
RF = 'apps/crates/core/rusteda-rf-contract/src/'
LAYOUT = 'modules/RustLayout/crates/rustlayout-edit/src/'
SCHEM = 'modules/RustSchem/crates/rustschem-core/src/'
APP = 'modules/RustLayout/crates/rustlayout-app/src/focus.rs'
EMS = 'modules/RustEMS/crates/'
SRAM = 'modules/RustSys/crates/engines/rustsys/src/sram_infer.rs'
RECORDS = {
    'rusteda.design.v1': ('Design',[FLOW+'design.rs']),
    'rustschem.edit.v1': ('EditBatch',[SCHEM+f+'.rs' for f in ('tx','geom','schema')]),
    'rustlayout.edit.v1': ('EditBatch',[LAYOUT+f+'.rs' for f in ('ops','model','em','provider')]),
    'rusteda.focus.v1': ('FocusMessage',[APP]),
    'rusteda.ams-design.v1': ('AmsDesignDoc',[AMS+'design.rs']),
    'rusteda.ams-run.v1': ('AmsRunConfig',['apps/crates/apps/rusteda-ams/src/config.rs']),
    'rusteda.sync.v1': ('SyncLockDoc',[AMS+'sync.rs']),
    'rusteda.macro-abstract.v1': ('MacroAbstractDoc',[AMS+'physical.rs']),
    'rusteda.em-port.v1': ('EmPortDoc',[RF+'em_port.rs']),
    'rusteda.rf-partition.v1': ('RfPartitionDoc',[RF+'partition.rs',RF+'em_port.rs']),
    'rusteda.rf-sweep.v1': ('RfSweepDoc',[RF+'sweep.rs']),
    'rusteda.pcell-jacobian.v1': ('PcellJacobianDoc',[RF+'jacobian.rs']),
    'rusteda.rf-opt.v1': ('RfOptSpec',[FLOW+'rf_opt.rs', FLOW+'rf_opt/oracle.rs']),
    'rustems.ports.v1': ('PortMap',[EMS+'rustems-frontends/src/port_map.rs',EMS+'rustems-geom/src/types.rs']),
    'rustsram.infer.v1': ('Manifest',[SRAM]),
}


def obj(fields, required=None, extra=False):
    return {'type':'object','properties':fields,
            'required':list(fields if required is None else required),'additionalProperties':extra}


def array(item, **kw):
    return dict(type='array',items=item,**kw)


def split_list(body):
    """Split fields at top-level commas while preserving nested attributes and types."""
    level = start = 0
    for pos,ch in enumerate(body):
        if ch in '<[{(':
            level += 1
        if ch in '>]})':
            level -= 1
        if ch == ',' and level == 0:
            if body[start:pos].strip():
                yield body[start:pos].strip()
            start = pos+1
    require(level == 0, 'unbalanced field list')
    if body[start:].strip():
        yield body[start:].strip()


def attribute(attrs, name):
    found = re.search(r'\b'+name+r'\s*=\s*"([^"]+)"',attrs)
    return found[1] if found else None


def stripped(s):
    attrs = []
    while s.startswith('#['):
        match = re.match(r'#\[(.*?)\]\s*',s,re.S)
        require(match, 'unrecognized field attribute')
        attrs.append(match[1])
        s = s[match.end():]
    return ' '.join(attrs), re.sub(r'^pub(?:\([^)]*\))?\s+','',s)


def wire_name(name, attrs, style):
    if alias := attribute(attrs,'rename'):
        return alias
    if style == 'snake_case':
        return re.sub(r'(?<!^)([A-Z])',r'_\1',name).lower()
    if style == 'lowercase':
        return name.lower()
    if style == 'UPPERCASE':
        return name.upper()
    require(style is None, f'unrecognized variant naming {style}')
    return name


class Contract:
    def __init__(self, sources):
        self.texts = [re.sub(r'//[^\n]*','',local(p).read_text()) for p in sources]
        self.defs = {}

    def shape(self, kind):
        t = kind.strip().removeprefix("oracle::")
        if t in ('String','PathBuf'):
            return STRING
        if t in ('f32','f64'):
            return NUMBER
        if t == 'bool':
            return BOOL
        if t == 'serde_json::Value':
            return {}
        if t in ('ComplexOhm','ComplexGamma'):
            return array(NUMBER,minItems=2,maxItems=2)
        if re.fullmatch(r'[iu](8|16|32|64|size)',t):
            size = 64 if t.endswith('size') else int(t[1:])
            top = 2 ** (size - int(t[0]=='i'))
            return dict(type='integer',minimum=0 if t[0]=='u' else -top,maximum=top-1)
        if m := re.fullmatch(r'(Option|Vec|BTreeMap)<(.+)>',t,re.S):
            if m[1]=='Option':
                return {'anyOf':[self.shape(m[2]),{'type':'null'}]}
            if m[1]=='Vec':
                return array(self.shape(m[2]))
            key, item = split_list(m[2])
            require(key in ('String','u32'), f'unexpected map key {key}')
            result = dict(type='object',additionalProperties=self.shape(item))
            if key=='u32':
                result['propertyNames'] = dict(pattern=r'^(0|[1-9][0-9]*)$')
            return result
        if m := re.fullmatch(r'\[(.+);\s*(\d+)\]',t):
            return array(self.shape(m[1]), minItems=int(m[2]),maxItems=int(m[2]))
        if t not in self.defs:
            self.defs[t] = self.record(t)
        return {'$ref':'#/$defs/'+t}

    def fields(self, body, default=False):
        props, required = {}, []
        for field in split_list(body):
            attrs, text = stripped(field)
            key, ty = text.split(':',1)
            ty = ty.strip()
            key = attribute(attrs,'rename') or key
            if 'flatten' in attrs:
                inner = self.record(ty)
                props.update(inner['properties'])
                required.extend(inner['required'])
                continue
            require(re.fullmatch(r'\w+',key) and key not in props and
                    not re.search(r'\b(skip|skip_deserializing|untagged|with)\b',attrs),
                    f'unsupported field {field}')
            decoder = attribute(attrs,'deserialize_with')
            require(decoder in (None,'schema','check_schema','null_as_empty'), f'unknown decoder {decoder}')
            shape = self.shape(ty)
            if decoder == 'null_as_empty':
                shape = {'type':['string','null']}
            props[key] = shape
            if not (default or re.search(r'\bdefault\b',attrs) or ty.startswith('Option<')):
                required.append(key)
            # Publish the canonical spelling. Reject two spellings of a single field.
            for alias in re.findall(r'\balias\s*=\s*"([^"]+)"',attrs):
                require(key not in required, 'required field alias needs explicit union')
                props[alias] = shape
        result = obj(props,required)
        pairs = [(k,attribute(a,'alias')) for a,k in
                 ((a, t.split(':',1)[0]) for a,t in map(stripped,split_list(body))) if attribute(a,'alias')]
        if pairs:
            result['allOf'] = [{'not':{'required':[k,v]}} for k,v in pairs]
        return result

    def record(self, name):
        for text in self.texts:
            m = re.search(r'(?m)^(?:pub(?:\([^)]*\))?\s+)?(struct|enum)\s+'+re.escape(name)+
                          r'\s*\{([\s\S]*?)^\}',text)
            if m:
                break
        require(m, f'unknown record {name}')
        attrs = text[:m.start()].rsplit('#[derive',1)[-1]
        if m[1]=='struct':
            return self.fields(m[2], bool(re.search(r'#\[serde\(default\b',attrs)))
        tag = attribute(attrs,'tag')
        style = attribute(attrs,'rename_all')
        literals, choices = [], []
        for entry in split_list(m[2]):
            attr, variant = stripped(entry)
            item = re.fullmatch(r'(\w+)(?:\s*\{(.*)\})?',variant,re.S)
            require(item, f'unsupported variant {variant}')
            label = wire_name(item[1],attr,style)
            if not tag and item[2] is None:
                literals += [label, *re.findall(r'alias\s*=\s*"([^"]+)"',attr)]
                continue
            payload = self.fields(item[2] or '')
            if tag:
                payload['properties'][tag] = {'const':label}
                payload['required'].append(tag)
                choices.append(payload)
            else:
                choices.append(obj({label:payload}))
        if literals:
            choices.append({'enum':literals})
        return choices[0] if len(choices)==1 else {'oneOf':choices}

    def root(self,name,kind):
        result = self.record(kind)
        tag = 'format' if name == 'rustsram.infer.v1' else 'schema'
        require(tag in result['required'], f'wrong discriminator {name}')
        result['properties'][tag] = {'const':name}
        if name == 'rusteda.design.v1':
            result['anyOf'] = [dict(required=[key],properties={key:{'type':'string','minLength':1}})
                               for key in ('clock_port','sdc')]
            props = result['properties']
            props['rtl_files'].update(minItems=1,maxItems=128)
            props['clock_period_ns'] = dict(type='number',exclusiveMinimum=0)
            props['threads']['anyOf'][0].update(minimum=1,maximum=1024)
        if self.defs:
            result['$defs'] = self.defs
        return result


def envelopes():
    error = obj({'code':STRING,'message':STRING},extra=True)
    optional_error = {'anyOf':[error,{'type':'null'}]}
    verdict = {'enum':['passed','failed','partial','missing','skipped','blocked','unverified','error']}
    coverage = obj({**{k:UINT for k in ('passed','missing','failed_or_blocked','partial','skipped','total')},
                    'skipped_checks':array(STRING)},extra=True)
    report = obj(dict(ok=BOOL,verdict=verdict,metrics=coverage),extra=True)
    evidence = obj(dict(verdict=verdict,error=optional_error,metrics={'type':['object','null']}),extra=True)
    step = obj(dict(step=STRING,status=STRING,cache_hit=BOOL,evidence=evidence,
                    elapsed_seconds=NUMBER,cache_key=STRING,receipt=STRING),
               ('step','status','cache_hit','evidence'),True)
    receipt = dict(command={'const':'rusteda flow run'},design_name=STRING,top_module=STRING,
                   verify_mode={'enum':['native','referee']},scl=STRING,pdk=STRING,
                   lec=BOOL,lint=BOOL,python_subprocesses=UINT,
                   steps=array(step),manufacturability={'anyOf':[report,{'type':'null'}]})
    flow = obj(dict(schema={'const':'rusteda.v1'},ok=BOOL,error=optional_error,
                    command=STRING),('schema','ok'),True)
    flow['allOf'] = [
        {'if':{'properties':{'ok':{'const':True}}},
         'then':{'properties':{'error':{'type':'null'}}}},
        {'if':{'required':['command','steps','manufacturability'],
               'properties':{'command':{'const':'rusteda flow run'}}},
         'then':obj(receipt,extra=True)}]
    flow['$defs'] = {'receipt':obj(dict(schema={'const':'rusteda.v1'},ok=BOOL,error=optional_error,
                                       **receipt),extra=True)}
    def event(tag, fields):
        return obj(dict(schema={'const':'rusteda.flow-exec.event.v1'}, event={'const':tag},
                        t={'type':'number','minimum':0}, unix_time=NUMBER, **fields), extra=True)
    step_info = dict(id=STRING,kind={'enum':['render','command']})
    events = {'oneOf':[
        event('run_started',dict(manifest=STRING,manifest_sha256=SHA,output=STRING,steps=UINT,pid=UINT)),
        event('step_started',dict(**step_info,pid=UINT)),
        event('step_failed',dict(**step_info,wall_seconds=NUMBER,error=error)),
        event('step_finished',dict(**step_info,wall_seconds=NUMBER)),
        event('run_finished',dict(status=STRING,wall_seconds=NUMBER,steps_completed=UINT,
                                  error=optional_error,executor_user_seconds=NUMBER,
                                  executor_system_seconds=NUMBER))]}
    return {'rusteda.v1':flow,'rusteda.flow-exec.event.v1':events}


def examples():
    # Input examples demonstrate structural validity, without executing a job.
    domain = {'core':dict(supply_net='VDD',ground_net='VSS',nominal_v=1.5)}
    clock = dict(signal='clk',period_fs=10000000,high_fs=5000000)
    region = dict(id='winding',cell_name='L1',geometry=dict(kind='cell_bounds'),
                  f_start_ghz=1,f_stop_ghz=10,points=10)
    port = dict(name='in',region_id='winding',
                positive=dict(layer='TopMetal2',edge_dbu=[0,0,500,0],dir_deg=270))
    pins = [dict(name=name,width=width,direction='output' if name=='dout' else 'input')
            for name,width in [('clk',1),('en',1),('we',1),('wmask',8),('addr',4),('din',8),('dout',8)]]
    rev = 'sha256:'+'1'*64
    return {
        'rusteda.v1':read(ROOT/'benchmarks/loop/native-example.json'),
        'rusteda.design.v1':read(ROOT/'examples/first-chip/ihp.design.json'),
        'rusteda.flow-exec.event.v1':dict(event='step_started',t=0.1,unix_time=1780000000,
                                          id='read',kind='command',pid=132),
        'rustschem.edit.v1':dict(base_rev=rev,ops=[dict(op='set_param',refdes='R1',key='r',value='2k')]),
        'rustlayout.edit.v1':dict(base_rev=rev,ops=[dict(op='add_rect',cell='TOP',layer=8,
                                                        purpose=0,rect=[0,0,1000,200])]),
        'rusteda.focus.v1':dict(origin='rustschem',seq=7,targets=[dict(kind='net',block='top',net='clk')]),
        'rusteda.ams-design.v1':dict(top='mixed',elec_rev=rev,bindings_sha256=rev,
                                     cells={'gain':dict(id='gain',name='gain',kind='analog',
                                                       ports=[],views={'analog':'gain.sp'})},
                                     instances=[],nets=[],power_domains=domain,bridges=[]),
        'rusteda.ams-run.v1':dict(name='trial',stop_time_fs=100000000,tstep_s=1e-10,
                                  analog=dict(netlist='analog.sp'),digital=dict(top='driver',sources=['driver.sv'],
                                                                                clock=clock),
                                  power_domains=domain,bridges=[dict(bridge_id='b1',kind='d2a',domain_id='core',
                                                                    analog_net='vin',digital_port='out',
                                                                    r_hi_resistor='Rhi',r_lo_resistor='Rlo')]),
        'rusteda.sync.v1':dict(sync_rev=1,blocks={'core':dict(schem=dict(path='core.rschem',elec_rev=rev),
                                                             stale=['layout'])}),
        'rusteda.macro-abstract.v1':dict(master='gain',pdk='ihp-sg13g2',
                                         source=dict(schem='gain.rschem',elec_rev=rev),
                                         interface=dict(size_dbu=[8000,4000],orientations=['N'],
                                                        halo_dbu=[0,0,0,0],pins=[],obs=[],route_through=[]),
                                         timing=dict(model='stub',pins={}), views=dict(lib={}),
                                         evidence=dict(contract=dict(status='unlocked'),drc=dict(status='unverified'),
                                                       lvs=dict(status='unverified'),pex=dict(status='absent')),
                                         revs=dict(interface_rev=rev,body_rev=rev)),
        'rusteda.em-port.v1':dict(cell='coil',pdk='ihp-sg13g2',dbu_per_micron=1000,regions=[region],ports=[port]),
        'rusteda.rf-partition.v1':dict(pdk='ihp-sg13g2',top_cell='coil',mode='per_block',
                                       em_regions=[dict(region,ports=[port],cdl_master='L1')],rcx_cut_cells=['L1']),
        'rusteda.rf-sweep.v1':dict(kind='power_sweep',design='pa',axes=dict(freq_hz=[2.4e9],pin_dbm=[-10]),
                                   points=[dict(freq_hz=2.4e9,pin_dbm=-10,converged=True,pout_dbm=-2)]),
        'rusteda.pcell-jacobian.v1':dict(cell_name='L1',pcell_kind='spiral',dbu_per_micron=1000,
                                        mappings=[dict(pcell_param='width',unit='nm',bounds=[500,1500],
                                                       grid_snap_dbu=5,terms=[dict(weight=1,adjoint_param_kind=dict(
                                                           kind='shape_width',shape_ids=['s1'],axis='x'))])]),
        'rusteda.rf-opt.v1':dict(design='coil',variables=[dict(name='width',lower=1,upper=3,initial=2,
                                                              bindings=[dict(kind='layout_pcell_param',cell='TOP',
                                                                             uid='u1',param='width')])],
                                 oracle_cmd=['evaluator-supplied-oracle']),
        'rustems.ports.v1':dict(ports=[dict(name='P1',kind='edge',z0_ohm=50,
                                            positive=dict(mode='coordinate',layer='TopMetal2',x_mm=0.02,
                                                          y_mm=0.05,width_mm=0.005,direction_deg=90))]),
        'rustsram.infer.v1':dict(macros=[dict(cell_name='rustsram_1p_16x8',instance_path='top.mem',
                                             kind='1p',depth=16,width=8,bits=128,read_policy='no_change',
                                             has_write_mask=False,mask_granularity=8,pins=pins)]),
    }


INVALID = {
    'rusteda.v1':('ok','yes'), 'rusteda.design.v1':('clock_period_ns',0),
    'rusteda.flow-exec.event.v1':('event','unknown'), 'rustschem.edit.v1':('ops',[{'op':'set_param'}]),
    'rustlayout.edit.v1':('ops',[{'op':'add_rect','cell':'TOP','layer':8,'rect':[0,0,1]}]),
    'rusteda.focus.v1':('seq',-1), 'rusteda.ams-design.v1':('instances',{}),
    'rusteda.ams-run.v1':('stop_time_fs',-1), 'rusteda.sync.v1':('blocks',[]),
    'rusteda.macro-abstract.v1':('interface',{'size_dbu':[1]}), 'rusteda.em-port.v1':('regions',[{}]),
    'rusteda.rf-partition.v1':('mode','inferred'), 'rusteda.rf-sweep.v1':('points',[{'converged':'yes'}]),
    'rusteda.pcell-jacobian.v1':('mappings',[{'bounds':[0]}]), 'rusteda.rf-opt.v1':('variables',[{}]),
    'rustems.ports.v1':('ports',[{'name':'P1'}]), 'rustsram.infer.v1':('macros',[{'width':-1}]),
}


def outputs():
    from jsonschema import Draft202012Validator
    schemas = envelopes()
    for name,(kind,paths) in RECORDS.items():
        schemas[name] = Contract(paths).root(name,kind)
    samples = examples()
    result = {}
    require(samples.keys() == schemas.keys() == INVALID.keys() and len(samples)==17,'contract inventory')
    for name, schema in schemas.items():
        tag = 'format' if name=='rustsram.infer.v1' else 'schema'
        schema.update({'$schema':DRAFT,'$id':DOMAIN+'contracts/'+name+'.schema.json','title':name})
        Draft202012Validator.check_schema(schema)
        check = Draft202012Validator(schema)
        good = {tag:name,**samples[name]}
        check.validate(good)
        if name == 'rusteda.v1':
            check.evolve(schema=schema['$defs']['receipt']).validate(good)
        field, value = INVALID[name]
        bad = {**good,field:value}
        require(not check.is_valid(bad) and not check.is_valid(dict(good,**{tag:'unknown'})),
                f'accepted invalid sample for {name}')
        tests = {'pass':{'payload':good,'valid':True},'fail':{'payload':bad,'valid':False},
                 'skipped':{'payload':None,'valid':None,'reason':'No request or observation was produced.'}}
        if name == 'rusteda.v1':
            partial = read(ROOT/'benchmarks/loop/skipped-example.json')
            check.evolve(schema=schema['$defs']['receipt']).validate(partial)
            require(partial['ok'] is False and partial['manufacturability']['metrics']['skipped_checks'] == ['lec'],
                    'expected omitted proof')
            tests['skipped'] = dict(payload=partial, valid=True, reason='Native proof omitted. Ineligible.')
        require(not check.is_valid(None),f'null input for {name}')
        for suffix, doc in [('schema',schema),('examples',tests)]:
            path = ROOT/'docs/contracts'/f'{name}.{suffix}.json'
            result[path] = json.dumps(doc,ensure_ascii=False,allow_nan=False,indent=2)+'\n'
    return result
