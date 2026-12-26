import TriAI.E2EH

namespace TriAI.Business
open TriAI.E2E

inductive Atom where
  | R01 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R02 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R03 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R04 (a0 : Nat) (a1 : Nat)
  | R05 (a0 : Nat) (a1 : Nat)
  | R06 (a0 : Nat) (a1 : Nat)
  | R07 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R08 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R09 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R10 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R11 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R12 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R13 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R14 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R15 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R16 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R17 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R18 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R19 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R20 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R21 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R22 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R23 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R24 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat) (a4 : Nat)
  | R25 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat) (a4 : Nat)
  | R26 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat) (a4 : Nat)
  | R27 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R28 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R29 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R30 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R31 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R32 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R33 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R34 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R35 (a0 : Nat) (a1 : Nat)
  | R36 (a0 : Nat) (a1 : Nat)
  | R37 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R38 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R39 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R40 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R41 (a0 : Nat) (a1 : Nat)
  | R42 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R43 (a0 : Nat) (a1 : Nat)
  | R44 (a0 : Nat) (a1 : Nat)
  | R45 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R46 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R47 (a0 : Nat) (a1 : Nat)
  | R48 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R49 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R50 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R51 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R52 (a0 : Nat) (a1 : Nat)
  | R53 (a0 : Nat) (a1 : Nat)
  | R54 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R55 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R56 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R57 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R58 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R59 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R60 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R61 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R62 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat) (a4 : Nat) (a5 : Nat)
  | R63 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R64 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R65 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat) (a4 : Nat)
  | R66 (a0 : Nat) (a1 : Nat)
  | R67 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R68 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R69 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R70 (a0 : Nat) (a1 : Nat)
  | R71 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R72 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R73 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R74 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R75 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R76 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R77 (a0 : Nat) (a1 : Nat)
  | R78 (a0 : Nat) (a1 : Nat)
  | R79 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat) (a4 : Nat)
  | R80 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat) (a4 : Nat) (a5 : Nat) (a6 : Nat)
  | R81 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R82 (a0 : Nat) (a1 : Nat) (a2 : Nat) (a3 : Nat)
  | R83 (a0 : Nat) (a1 : Nat) (a2 : Nat)
  | R84 (a0 : Nat) (a1 : Nat)
  | R85 (a0 : Nat) (a1 : Nat)

def answerB (db : Base) : Atom → Bool
  | .R01 a0 a1 a2 => R01B db a0 a1 a2
  | .R02 a0 a1 a2 a3 => R02B db a0 a1 a2 a3
  | .R03 a0 a1 a2 => R03B db a0 a1 a2
  | .R04 a0 a1 => R04B db a0 a1
  | .R05 a0 a1 => R05B db a0 a1
  | .R06 a0 a1 => R06B db a0 a1
  | .R07 a0 a1 a2 => R07B db a0 a1 a2
  | .R08 a0 a1 a2 => R08B db a0 a1 a2
  | .R09 a0 a1 a2 => R09B db a0 a1 a2
  | .R10 a0 a1 a2 => R10B db a0 a1 a2
  | .R11 a0 a1 a2 => R11B db a0 a1 a2
  | .R12 a0 a1 a2 => R12B db a0 a1 a2
  | .R13 a0 a1 a2 => R13B db a0 a1 a2
  | .R14 a0 a1 a2 => R14B db a0 a1 a2
  | .R15 a0 a1 a2 a3 => R15B db a0 a1 a2 a3
  | .R16 a0 a1 a2 => R16B db a0 a1 a2
  | .R17 a0 a1 a2 => R17B db a0 a1 a2
  | .R18 a0 a1 a2 => R18B db a0 a1 a2
  | .R19 a0 a1 a2 => R19B db a0 a1 a2
  | .R20 a0 a1 a2 => R20B db a0 a1 a2
  | .R21 a0 a1 a2 a3 => R21B db a0 a1 a2 a3
  | .R22 a0 a1 a2 => R22B db a0 a1 a2
  | .R23 a0 a1 a2 => R23B db a0 a1 a2
  | .R24 a0 a1 a2 a3 a4 => R24B db a0 a1 a2 a3 a4
  | .R25 a0 a1 a2 a3 a4 => R25B db a0 a1 a2 a3 a4
  | .R26 a0 a1 a2 a3 a4 => R26B db a0 a1 a2 a3 a4
  | .R27 a0 a1 a2 a3 => R27B db a0 a1 a2 a3
  | .R28 a0 a1 a2 a3 => R28B db a0 a1 a2 a3
  | .R29 a0 a1 a2 => R29B db a0 a1 a2
  | .R30 a0 a1 a2 => R30B db a0 a1 a2
  | .R31 a0 a1 a2 => R31B db a0 a1 a2
  | .R32 a0 a1 a2 => R32B db a0 a1 a2
  | .R33 a0 a1 a2 => R33B db a0 a1 a2
  | .R34 a0 a1 a2 => R34B db a0 a1 a2
  | .R35 a0 a1 => R35B db a0 a1
  | .R36 a0 a1 => R36B db a0 a1
  | .R37 a0 a1 a2 => R37B db a0 a1 a2
  | .R38 a0 a1 a2 => R38B db a0 a1 a2
  | .R39 a0 a1 a2 => R39B db a0 a1 a2
  | .R40 a0 a1 a2 => R40B db a0 a1 a2
  | .R41 a0 a1 => R41B db a0 a1
  | .R42 a0 a1 a2 a3 => R42B db a0 a1 a2 a3
  | .R43 a0 a1 => R43B db a0 a1
  | .R44 a0 a1 => R44B db a0 a1
  | .R45 a0 a1 a2 => R45B db a0 a1 a2
  | .R46 a0 a1 a2 => R46B db a0 a1 a2
  | .R47 a0 a1 => R47B db a0 a1
  | .R48 a0 a1 a2 => R48B db a0 a1 a2
  | .R49 a0 a1 a2 a3 => R49B db a0 a1 a2 a3
  | .R50 a0 a1 a2 => R50B db a0 a1 a2
  | .R51 a0 a1 a2 => R51B db a0 a1 a2
  | .R52 a0 a1 => R52B db a0 a1
  | .R53 a0 a1 => R53B db a0 a1
  | .R54 a0 a1 a2 => R54B db a0 a1 a2
  | .R55 a0 a1 a2 => R55B db a0 a1 a2
  | .R56 a0 a1 a2 => R56B db a0 a1 a2
  | .R57 a0 a1 a2 => R57B db a0 a1 a2
  | .R58 a0 a1 a2 => R58B db a0 a1 a2
  | .R59 a0 a1 a2 => R59B db a0 a1 a2
  | .R60 a0 a1 a2 a3 => R60B db a0 a1 a2 a3
  | .R61 a0 a1 a2 a3 => R61B db a0 a1 a2 a3
  | .R62 a0 a1 a2 a3 a4 a5 => R62B db a0 a1 a2 a3 a4 a5
  | .R63 a0 a1 a2 => R63B db a0 a1 a2
  | .R64 a0 a1 a2 => R64B db a0 a1 a2
  | .R65 a0 a1 a2 a3 a4 => R65B db a0 a1 a2 a3 a4
  | .R66 a0 a1 => R66B db a0 a1
  | .R67 a0 a1 a2 a3 => R67B db a0 a1 a2 a3
  | .R68 a0 a1 a2 => R68B db a0 a1 a2
  | .R69 a0 a1 a2 => R69B db a0 a1 a2
  | .R70 a0 a1 => R70B db a0 a1
  | .R71 a0 a1 a2 a3 => R71B db a0 a1 a2 a3
  | .R72 a0 a1 a2 => R72B db a0 a1 a2
  | .R73 a0 a1 a2 => R73B db a0 a1 a2
  | .R74 a0 a1 a2 a3 => R74B db a0 a1 a2 a3
  | .R75 a0 a1 a2 => R75B db a0 a1 a2
  | .R76 a0 a1 a2 => R76B db a0 a1 a2
  | .R77 a0 a1 => R77B db a0 a1
  | .R78 a0 a1 => R78B db a0 a1
  | .R79 a0 a1 a2 a3 a4 => R79B db a0 a1 a2 a3 a4
  | .R80 a0 a1 a2 a3 a4 a5 a6 => R80B db a0 a1 a2 a3 a4 a5 a6
  | .R81 a0 a1 a2 a3 => R81B db a0 a1 a2 a3
  | .R82 a0 a1 a2 a3 => R82B db a0 a1 a2 a3
  | .R83 a0 a1 a2 => R83B db a0 a1 a2
  | .R84 a0 a1 => R84B db a0 a1
  | .R85 a0 a1 => R85B db a0 a1

def answerP (db : Base) : Atom → Prop
  | .R01 a0 a1 a2 => R01P db a0 a1 a2
  | .R02 a0 a1 a2 a3 => R02P db a0 a1 a2 a3
  | .R03 a0 a1 a2 => R03P db a0 a1 a2
  | .R04 a0 a1 => R04P db a0 a1
  | .R05 a0 a1 => R05P db a0 a1
  | .R06 a0 a1 => R06P db a0 a1
  | .R07 a0 a1 a2 => R07P db a0 a1 a2
  | .R08 a0 a1 a2 => R08P db a0 a1 a2
  | .R09 a0 a1 a2 => R09P db a0 a1 a2
  | .R10 a0 a1 a2 => R10P db a0 a1 a2
  | .R11 a0 a1 a2 => R11P db a0 a1 a2
  | .R12 a0 a1 a2 => R12P db a0 a1 a2
  | .R13 a0 a1 a2 => R13P db a0 a1 a2
  | .R14 a0 a1 a2 => R14P db a0 a1 a2
  | .R15 a0 a1 a2 a3 => R15P db a0 a1 a2 a3
  | .R16 a0 a1 a2 => R16P db a0 a1 a2
  | .R17 a0 a1 a2 => R17P db a0 a1 a2
  | .R18 a0 a1 a2 => R18P db a0 a1 a2
  | .R19 a0 a1 a2 => R19P db a0 a1 a2
  | .R20 a0 a1 a2 => R20P db a0 a1 a2
  | .R21 a0 a1 a2 a3 => R21P db a0 a1 a2 a3
  | .R22 a0 a1 a2 => R22P db a0 a1 a2
  | .R23 a0 a1 a2 => R23P db a0 a1 a2
  | .R24 a0 a1 a2 a3 a4 => R24P db a0 a1 a2 a3 a4
  | .R25 a0 a1 a2 a3 a4 => R25P db a0 a1 a2 a3 a4
  | .R26 a0 a1 a2 a3 a4 => R26P db a0 a1 a2 a3 a4
  | .R27 a0 a1 a2 a3 => R27P db a0 a1 a2 a3
  | .R28 a0 a1 a2 a3 => R28P db a0 a1 a2 a3
  | .R29 a0 a1 a2 => R29P db a0 a1 a2
  | .R30 a0 a1 a2 => R30P db a0 a1 a2
  | .R31 a0 a1 a2 => R31P db a0 a1 a2
  | .R32 a0 a1 a2 => R32P db a0 a1 a2
  | .R33 a0 a1 a2 => R33P db a0 a1 a2
  | .R34 a0 a1 a2 => R34P db a0 a1 a2
  | .R35 a0 a1 => R35P db a0 a1
  | .R36 a0 a1 => R36P db a0 a1
  | .R37 a0 a1 a2 => R37P db a0 a1 a2
  | .R38 a0 a1 a2 => R38P db a0 a1 a2
  | .R39 a0 a1 a2 => R39P db a0 a1 a2
  | .R40 a0 a1 a2 => R40P db a0 a1 a2
  | .R41 a0 a1 => R41P db a0 a1
  | .R42 a0 a1 a2 a3 => R42P db a0 a1 a2 a3
  | .R43 a0 a1 => R43P db a0 a1
  | .R44 a0 a1 => R44P db a0 a1
  | .R45 a0 a1 a2 => R45P db a0 a1 a2
  | .R46 a0 a1 a2 => R46P db a0 a1 a2
  | .R47 a0 a1 => R47P db a0 a1
  | .R48 a0 a1 a2 => R48P db a0 a1 a2
  | .R49 a0 a1 a2 a3 => R49P db a0 a1 a2 a3
  | .R50 a0 a1 a2 => R50P db a0 a1 a2
  | .R51 a0 a1 a2 => R51P db a0 a1 a2
  | .R52 a0 a1 => R52P db a0 a1
  | .R53 a0 a1 => R53P db a0 a1
  | .R54 a0 a1 a2 => R54P db a0 a1 a2
  | .R55 a0 a1 a2 => R55P db a0 a1 a2
  | .R56 a0 a1 a2 => R56P db a0 a1 a2
  | .R57 a0 a1 a2 => R57P db a0 a1 a2
  | .R58 a0 a1 a2 => R58P db a0 a1 a2
  | .R59 a0 a1 a2 => R59P db a0 a1 a2
  | .R60 a0 a1 a2 a3 => R60P db a0 a1 a2 a3
  | .R61 a0 a1 a2 a3 => R61P db a0 a1 a2 a3
  | .R62 a0 a1 a2 a3 a4 a5 => R62P db a0 a1 a2 a3 a4 a5
  | .R63 a0 a1 a2 => R63P db a0 a1 a2
  | .R64 a0 a1 a2 => R64P db a0 a1 a2
  | .R65 a0 a1 a2 a3 a4 => R65P db a0 a1 a2 a3 a4
  | .R66 a0 a1 => R66P db a0 a1
  | .R67 a0 a1 a2 a3 => R67P db a0 a1 a2 a3
  | .R68 a0 a1 a2 => R68P db a0 a1 a2
  | .R69 a0 a1 a2 => R69P db a0 a1 a2
  | .R70 a0 a1 => R70P db a0 a1
  | .R71 a0 a1 a2 a3 => R71P db a0 a1 a2 a3
  | .R72 a0 a1 a2 => R72P db a0 a1 a2
  | .R73 a0 a1 a2 => R73P db a0 a1 a2
  | .R74 a0 a1 a2 a3 => R74P db a0 a1 a2 a3
  | .R75 a0 a1 a2 => R75P db a0 a1 a2
  | .R76 a0 a1 a2 => R76P db a0 a1 a2
  | .R77 a0 a1 => R77P db a0 a1
  | .R78 a0 a1 => R78P db a0 a1
  | .R79 a0 a1 a2 a3 a4 => R79P db a0 a1 a2 a3 a4
  | .R80 a0 a1 a2 a3 a4 a5 a6 => R80P db a0 a1 a2 a3 a4 a5 a6
  | .R81 a0 a1 a2 a3 => R81P db a0 a1 a2 a3
  | .R82 a0 a1 a2 a3 => R82P db a0 a1 a2 a3
  | .R83 a0 a1 a2 => R83P db a0 a1 a2
  | .R84 a0 a1 => R84P db a0 a1
  | .R85 a0 a1 => R85P db a0 a1

theorem atoms (db : Base) (q : Atom) : answerB db q = true ↔ answerP db q := by
  cases q with
  | R01 a0 a1 a2 => exact R01_correct db a0 a1 a2
  | R02 a0 a1 a2 a3 => exact R02_correct db a0 a1 a2 a3
  | R03 a0 a1 a2 => exact R03_correct db a0 a1 a2
  | R04 a0 a1 => exact R04_correct db a0 a1
  | R05 a0 a1 => exact R05_correct db a0 a1
  | R06 a0 a1 => exact R06_correct db a0 a1
  | R07 a0 a1 a2 => exact R07_correct db a0 a1 a2
  | R08 a0 a1 a2 => exact R08_correct db a0 a1 a2
  | R09 a0 a1 a2 => exact R09_correct db a0 a1 a2
  | R10 a0 a1 a2 => exact R10_correct db a0 a1 a2
  | R11 a0 a1 a2 => exact R11_correct db a0 a1 a2
  | R12 a0 a1 a2 => exact R12_correct db a0 a1 a2
  | R13 a0 a1 a2 => exact R13_correct db a0 a1 a2
  | R14 a0 a1 a2 => exact R14_correct db a0 a1 a2
  | R15 a0 a1 a2 a3 => exact R15_correct db a0 a1 a2 a3
  | R16 a0 a1 a2 => exact R16_correct db a0 a1 a2
  | R17 a0 a1 a2 => exact R17_correct db a0 a1 a2
  | R18 a0 a1 a2 => exact R18_correct db a0 a1 a2
  | R19 a0 a1 a2 => exact R19_correct db a0 a1 a2
  | R20 a0 a1 a2 => exact R20_correct db a0 a1 a2
  | R21 a0 a1 a2 a3 => exact R21_correct db a0 a1 a2 a3
  | R22 a0 a1 a2 => exact R22_correct db a0 a1 a2
  | R23 a0 a1 a2 => exact R23_correct db a0 a1 a2
  | R24 a0 a1 a2 a3 a4 => exact R24_correct db a0 a1 a2 a3 a4
  | R25 a0 a1 a2 a3 a4 => exact R25_correct db a0 a1 a2 a3 a4
  | R26 a0 a1 a2 a3 a4 => exact R26_correct db a0 a1 a2 a3 a4
  | R27 a0 a1 a2 a3 => exact R27_correct db a0 a1 a2 a3
  | R28 a0 a1 a2 a3 => exact R28_correct db a0 a1 a2 a3
  | R29 a0 a1 a2 => exact R29_correct db a0 a1 a2
  | R30 a0 a1 a2 => exact R30_correct db a0 a1 a2
  | R31 a0 a1 a2 => exact R31_correct db a0 a1 a2
  | R32 a0 a1 a2 => exact R32_correct db a0 a1 a2
  | R33 a0 a1 a2 => exact R33_correct db a0 a1 a2
  | R34 a0 a1 a2 => exact R34_correct db a0 a1 a2
  | R35 a0 a1 => exact R35_correct db a0 a1
  | R36 a0 a1 => exact R36_correct db a0 a1
  | R37 a0 a1 a2 => exact R37_correct db a0 a1 a2
  | R38 a0 a1 a2 => exact R38_correct db a0 a1 a2
  | R39 a0 a1 a2 => exact R39_correct db a0 a1 a2
  | R40 a0 a1 a2 => exact R40_correct db a0 a1 a2
  | R41 a0 a1 => exact R41_correct db a0 a1
  | R42 a0 a1 a2 a3 => exact R42_correct db a0 a1 a2 a3
  | R43 a0 a1 => exact R43_correct db a0 a1
  | R44 a0 a1 => exact R44_correct db a0 a1
  | R45 a0 a1 a2 => exact R45_correct db a0 a1 a2
  | R46 a0 a1 a2 => exact R46_correct db a0 a1 a2
  | R47 a0 a1 => exact R47_correct db a0 a1
  | R48 a0 a1 a2 => exact R48_correct db a0 a1 a2
  | R49 a0 a1 a2 a3 => exact R49_correct db a0 a1 a2 a3
  | R50 a0 a1 a2 => exact R50_correct db a0 a1 a2
  | R51 a0 a1 a2 => exact R51_correct db a0 a1 a2
  | R52 a0 a1 => exact R52_correct db a0 a1
  | R53 a0 a1 => exact R53_correct db a0 a1
  | R54 a0 a1 a2 => exact R54_correct db a0 a1 a2
  | R55 a0 a1 a2 => exact R55_correct db a0 a1 a2
  | R56 a0 a1 a2 => exact R56_correct db a0 a1 a2
  | R57 a0 a1 a2 => exact R57_correct db a0 a1 a2
  | R58 a0 a1 a2 => exact R58_correct db a0 a1 a2
  | R59 a0 a1 a2 => exact R59_correct db a0 a1 a2
  | R60 a0 a1 a2 a3 => exact R60_correct db a0 a1 a2 a3
  | R61 a0 a1 a2 a3 => exact R61_correct db a0 a1 a2 a3
  | R62 a0 a1 a2 a3 a4 a5 => exact R62_correct db a0 a1 a2 a3 a4 a5
  | R63 a0 a1 a2 => exact R63_correct db a0 a1 a2
  | R64 a0 a1 a2 => exact R64_correct db a0 a1 a2
  | R65 a0 a1 a2 a3 a4 => exact R65_correct db a0 a1 a2 a3 a4
  | R66 a0 a1 => exact R66_correct db a0 a1
  | R67 a0 a1 a2 a3 => exact R67_correct db a0 a1 a2 a3
  | R68 a0 a1 a2 => exact R68_correct db a0 a1 a2
  | R69 a0 a1 a2 => exact R69_correct db a0 a1 a2
  | R70 a0 a1 => exact R70_correct db a0 a1
  | R71 a0 a1 a2 a3 => exact R71_correct db a0 a1 a2 a3
  | R72 a0 a1 a2 => exact R72_correct db a0 a1 a2
  | R73 a0 a1 a2 => exact R73_correct db a0 a1 a2
  | R74 a0 a1 a2 a3 => exact R74_correct db a0 a1 a2 a3
  | R75 a0 a1 a2 => exact R75_correct db a0 a1 a2
  | R76 a0 a1 a2 => exact R76_correct db a0 a1 a2
  | R77 a0 a1 => exact R77_correct db a0 a1
  | R78 a0 a1 => exact R78_correct db a0 a1
  | R79 a0 a1 a2 a3 a4 => exact R79_correct db a0 a1 a2 a3 a4
  | R80 a0 a1 a2 a3 a4 a5 a6 => exact R80_correct db a0 a1 a2 a3 a4 a5 a6
  | R81 a0 a1 a2 a3 => exact R81_correct db a0 a1 a2 a3
  | R82 a0 a1 a2 a3 => exact R82_correct db a0 a1 a2 a3
  | R83 a0 a1 a2 => exact R83_correct db a0 a1 a2
  | R84 a0 a1 => exact R84_correct db a0 a1
  | R85 a0 a1 => exact R85_correct db a0 a1

-- Parametric queries permit joins using a shared variable. Logical negation
-- concerns recorded membership, not truth about an unobserved world.
inductive Question where
  | atom (a : Atom)
  | both (p q : Question)
  | either (p q : Question)
  | absent (p : Question)
  | witness (p : Nat → Question)

def answer (db : Base) : Question → Bool
  | .atom a => answerB db a
  | .both p q => answer db p && answer db q
  | .either p q => answer db p || answer db q
  | .absent p => !(answer db p)
  | .witness p => db.ids.any fun x => answer db (p x)

def meaning (db : Base) : Question → Prop
  | .atom a => answerP db a
  | .both p q => meaning db p ∧ meaning db q
  | .either p q => meaning db p ∨ meaning db q
  | .absent p => ¬ meaning db p
  | .witness p => ∃ x ∈ db.ids, meaning db (p x)

theorem sufficient (db : Base) (q : Question) :
    answer db q = true ↔ meaning db q := by
  induction q with
  | atom a => exact atoms db a
  | both p q hp hq => simp only [answer, meaning, Bool.and_eq_true,hp,hq]
  | either p q hp hq => simp only [answer,meaning,Bool.or_eq_true,hp,hq]
  | absent p ih => simp only [answer,meaning,neg_ok,ih]
  | witness p ih => simp only [answer,meaning,List.any_eq_true,ih]

def collect (db : Base) (q : Nat → Question) :=
  db.ids.filter fun i => answer db (q i)

theorem allAnswers (db : Base) (q : Nat → Question) (i : Nat) :
    i ∈ collect db q ↔ i ∈ db.ids ∧ meaning db (q i) := by
  simp only [collect,List.mem_filter,sufficient]

-- Why is this caller subject to review? Join old code and decision evidence.
def reviewReason (t f g decision optionId rationale : Nat) : Question :=
  .witness fun frag => .both (.atom (.R19 t f g))
    (.both (.atom (.R62 t g decision optionId rationale frag))
      (.atom (.R74 t frag decision g)))

theorem reviewCorrect (db : Base) (t f g d o r : Nat) :
    answer db (reviewReason t f g d o r) = true ↔ ∃ i ∈ db.ids,
    R19P db t f g ∧ R62P db t g d o r i ∧ R74P db t i d g :=
  sufficient db (reviewReason t f g d o r)

end TriAI.Business
