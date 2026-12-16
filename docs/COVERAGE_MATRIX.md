# JapanHandbook — Exhaustive Japanese Civic Taxonomy & Ministry-Backed Coverage Matrix

> **Last Audited:** 2026-12-13  
> **Live Corpus Baseline:** **94 guides** · **13 regional hubs** (10 Kanto + 3 Kansai) · **16 City Hall counter packets** · **14 zero-JS calculators/tools** · **4 structured datasets** · **100% EN / JA / zh-Hans parity**.  
> **Methodology:** Cross-referenced Japan's Immigration Services Agency (*Guidebook on Living and Working*, `moj.go.jp`) plus all **18 national ministries & statutory agencies**, municipal ordinances, and 2025/2026 statutory edge cases against every guide, tool, area hub, and counter packet in this repository.

---

## 1. Master Coverage Scorecard by Genre

| # | Genre | Primary Ministries / Agencies | Itemized Topics | Covered | Partial | Missing (Edge/Gap) |
|---|---|---|---:|---:|---:|---:|
| 1 | **Immigration, Visas & Civil Registry** | ISA (`moj.go.jp`), MOJ, Digital Agency, MIC | 18 | 12 | 4 | 2 |
| 2 | **Municipal & Everyday Civic Infrastructure** | MIC, Digital Agency, MOE, Japan Post, NHK | 10 | 7 | 2 | 1 |
| 3 | **Housing, Renting, Buying & Building** | MLIT, JHF, MOE, METI, Local Wards | 21 | 18 | 2 | 1 |
| 4 | **Taxes, Banking, Pensions & Finance** | NTA, FSA, JPS (`nenkin.go.jp`), MIC, MOF | 18 | 13 | 4 | 1 |
| 5 | **Employment, Labor Law & Business** | MHLW, Hello Work, METI, NTA | 12 | 9 | 2 | 1 |
| 6 | **Healthcare, Insurance & Medications** | MHLW, Kyokai Kenpo, PMDA, Local Wards | 13 | 11 | 1 | 1 |
| 7 | **Pregnancy, Family, Childcare & Education** | CFA (`cfa.go.jp`), MEXT, JASSO, Local Wards | 12 | 11 | 1 | 0 |
| 8 | **Mobility, Driving, Bicycles & Aviation/Drones** | NPA, MLIT, NEXCO, JR, Local Police | 11 | 6 | 3 | 2 |
| 9 | **Law, Police, Consumer Protection & Scams** | NPA, CAA (`caa.go.jp`), Houterasu, Courts | 12 | 9 | 1 | 2 |
| 10 | **Digital Law, Copyright, Privacy & Telecoms** | Agency for Cultural Affairs (`bunka.go.jp`), PPC, MIC | 6 | 1 | 1 | 4 |
| 11 | **Customs, Pets, Agriculture & Restricted Gear** | Japan Customs (`customs.go.jp`), MAFF, NPA, MHLW | 7 | 3 | 1 | 3 |
| 12 | **Disasters, Emergencies, End-of-Life & Regional Expansion** | FDMA, JMA, MOFA, Prefectural Portals | 11 | 5 | 2 | 4 |
| | **TOTAL** | **18 National Ministries + Municipal Portals** | **151** | **105 (69.5%)** | **24 (15.9%)** | **22 (14.6%)** |

---

## 2. National Ministry & Statutory Agency Reference Directory

| Agency | Japanese | Primary Official Portal | Core Resident Jurisdiction |
|---|---|---|---|
| Immigration Services Agency (ISA) | 出入国在留管理庁 | `https://www.moj.go.jp/isa/` | Visas, Zairyu Card, HSP/PR, Re-entry, PR revocation, 14-day notifications |
| Ministry of Justice (MOJ) | 法務省 | `https://www.moj.go.jp/` | Naturalization (*kika*), marriage/divorce/joint custody, real estate registry, Legal Affairs Bureaus |
| Digital Agency | デジタル庁 | `https://www.digital.go.jp/` | MynaPortal, Maina Card, Special Residence Card integration, online moving notifications |
| Ministry of Internal Affairs & Communications (MIC) | 総務省 | `https://www.soumu.go.jp/` | Resident registry (*juminhyo*), Furusato Nozei, resident tax (*juminzei*), telecom/radio/Giteki |
| National Tax Agency (NTA) | 国税庁 | `https://www.nta.go.jp/` | Income tax (*kakutei shinkoku*), e-Tax, Blue Return, Invoice System, inheritance/gift/exit tax |
| Ministry of Finance / Japan Customs | 財務省・税関 | `https://www.customs.go.jp/` | ¥16,666 parcel duty rule, Form C-5360 unaccompanied baggage, ¥1M cash declarations, import bans |
| Ministry of Health, Labour & Welfare (MHLW) | 厚生労働省 | `https://www.mhlw.go.jp/` | NHI/Shakai Hoken, Yakkan Shoumei med imports, labor law/overtime/Rosai, Hello Work, disability certs |
| Japan Pension Service (JPS) | 日本年金機構 | `https://www.nenkin.go.jp/` | Kokumin/Kosei Nenkin, exemptions (*menjo*), lump-sum withdrawal, Social Security totalization |
| Ministry of Land, Infrastructure, Transport & Tourism (MLIT) | 国土交通省 | `https://www.mlit.go.jp/` | Rental restoration guidelines, ¥5M construction licenses (ETSURAN2), hazard maps, drones (`>=100g`), aviation |
| Ministry of Education, Culture, Sports, Science & Technology (MEXT) | 文部科学省 | `https://www.mext.go.jp/` | Public/international schools, foreign-student high school quotas, JASSO scholarships, Copyright Act (`bunka.go.jp`) |
| Children and Families Agency (CFA) | こども家庭庁 | `https://www.cfa.go.jp/` | Hoikuen daycare subsidies, Child Allowance (*jido teate*), childbirth grants, sick-child care |
| Ministry of Economy, Trade & Industry (METI) | 経済産業省 | `https://www.meti.go.jp/` | Startups, METI solar/FIT/eco subsidies, cooling-off/Specified Commercial Transactions Act |
| National Police Agency (NPA) | 警察庁 | `https://www.npa.go.jp/` | 110 / `#9110`, driver's license conversion (*gaiten*), 2026 bicycle blue tickets, Swords & Firearms Act, drones |
| Consumer Affairs Agency (CAA) | 消費者庁 | `https://www.caa.go.jp/` | Consumer Hotline `188`, cooling-off, dark-pattern subscription/gym traps, contractor scams |
| Financial Services Agency (FSA) | 金融庁 | `https://www.fsa.go.jp/` | NISA, bank KYC/6-month non-resident rules, AML remittance checks, licensed lenders |
| Ministry of the Environment (MOE) | 環境省 | `https://www.env.go.jp/` | Appliance recycling, municipal waste rules, pet microchipping/animal welfare |
| Ministry of Agriculture, Forestry & Fisheries (MAFF) | 農林水産省 | `https://www.maff.go.jp/` | Animal Quarantine Service (180-day rabies pet import), Plant Protection Station (food/meat/fruit bans), farmland act |
| Ministry of Foreign Affairs (MOFA) / FDMA / JMA | 外務省・消防庁・気象庁 | `https://www.mofa.go.jp/` · `https://www.fdma.go.jp/` · `https://www.jma.go.jp/` | Apostilles/consular auth, 119 ambulance & `#7119`, earthquake/tsunami/J-Alert warnings |

---

## 3. Itemized Genre-by-Genre Breakdown

### Genre 1: Immigration, Visas & Civil Registry (ISA / MOJ / Digital Agency)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Work Visas, HSP Points & Permanent Residency | Covered | `visas-permanent-residency-hsp-kanto` · `/tools/pr-points` · `/packets/permanent-residency-application` | ISA | Add explicit 2025/2026 PR-revocation link (see #1) |
| PR Revocation & Visa Scrutiny for Late Tax / NHI / Pension | **Missing** | — *(Filed: GitHub Issue **#1**)* | ISA / MIC / JPS | **P0:** 2024/2025 ICA amendment; intentional non-payment of `juminzei`/NHI/pension triggering PR revocation or 1-year renewal downgrade |
| Visa Renewal, Change of Status & 14-Day Job-Switch Notification | Covered | `visa-renewal-change-status-switching-jobs-kanto` · `/packets/visa-renewal-job-change` | ISA | Covers 3-month job-loss grace period & online ISA portal |
| Business Manager Visa, Tokyo Startup Visa, J-Find & J-Skip | Partial | `business-manager-startup-visa-tokyo-kanto` | ISA / METI | **P0 update:** Refresh for 2025/2026 Business Manager overhaul (higher capital/hiring/Japanese thresholds) |
| Digital Nomad Visa (6-Month Limit, No Zairyu/NHI, No Switch) | Partial | `remote-work-foreign-employer-eor-taxes-kanto` | ISA | **P1:** Dedicated section/guide on 6-month non-renewable cap, ¥10M income proof, mandatory private insurance, no in-country work-visa switch |
| Working Holiday Visa (Conversions, Taxes, 20.42% Non-Resident Rate) | **Missing** | — | MOFA / ISA / NTA | **P1:** Bilateral country list, 20.42% non-resident withholding trap, switching to work/spouse visa |
| Specified Skilled Worker (SSW / Tokutei Gino 1 & 2) & Ikusei Shuro | **Missing** | — | ISA | **P2:** 2027 Technical Intern Training → Ikusei Shuro transition & SSW2 family/PR eligibility |
| Student Visa, 28-Hour Permit & Post-Graduation Job-Hunting Visa | Covered | `student-visa-working-graduating-job-hunting-kanto` | ISA | Includes Designated Activities (*Tokutei Katsudo*) job-hunting status |
| Dependent Visas & 28-Hour Part-Time Work Income Caps | Covered | `dependent-visas-family-part-time-work-kanto` | ISA / MHLW | Covers ¥1.03M/¥1.3M/¥1.78M tax & insurance cliffs |
| Marriage, Spouse Visa & Divorce Notification | Covered | `spouse-visa-marriage-divorce-kanto` · `/packets/registering-marriage` | MOJ / ISA | Includes 14-day divorce notice & 6-month spouse status window |
| Bringing Parents & Short-Term Visitor Invitations | Covered | `bringing-parents-short-term-visitor-invitations-kanto` | MOFA / ISA | Includes elderly-parent Designated Activities edge case |
| Re-Entry Permits (Special 1-Year vs. 5-Year Formal) | Covered | `re-entry-permits-long-overseas-trips-kanto` | ISA | Covers PR absence risks & tax-residency traps |
| Naturalization (*Kika*) vs. Permanent Residency | Covered | `naturalization-kika-vs-permanent-residency-kanto` | MOJ | Covers renunciation of prior nationality & Legal Affairs Bureau timeline |
| Lost/Stolen Residence Card & Passport Renewal | Covered | `lost-stolen-residence-card-passport-kanto` | ISA / NPA | 14-day replacement deadline + police *ishitsubutsu* report |
| Ward Office Moving-In/Out, Juminhyo & Inkan Registration | Covered | `ward-office-juminhyo-inkan-moving-kanto` · `/packets/moving-in-ward-office` · `/packets/registering-personal-seal-inkan` | MIC | 14-day statutory move-in rule; online move-out via MynaPortal |
| Maina Card, MynaPortal & Health Insurance Integration | Covered | `maina-card-mynaportal-health-insurance-kanto` · `/packets/maina-card-renewal` | Digital Agency / MHLW | Includes 5-year cert vs 10-year card renewal & Qualification Confirmation (*Shikaku Kakuninsho*) |
| Special Integrated Residence + My Number Card (*Tokutei Zairyu*) | Partial | `maina-card-mynaportal-health-insurance-kanto` | ISA / Digital Agency | **P1:** Expand once 2026 unified card rollout details finalize |
| Apostilles, Notaries, Legal Alias (*Tsushomei*) & Translations | Partial | `embassy-apostille-official-translations-kanto` | MOFA / MIC | **P2:** Add dedicated step-by-step *tsushomei* (registered alias) ward rules & bank-name matching edge cases |

### Genre 2: Municipal & Everyday Civic Infrastructure (MIC / MOE / NHK / Post)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Utilities, Garbage Sorting, Sodai Gomi & Appliance Recycling | Covered | `utilities-garbage-sodai-gomi-disaster-prep-kanto` | MOE / Local Wards | Covers 4-appliance recycling fee (*Kaden Risaikuru*) |
| Mobile SIMs, Fiber Internet & NHK Broadcast Fees | Covered | `mobile-sim-home-internet-nhk-kanto` | MIC / NHK | Covers NHK Broadcasting Act Art. 64 & 2x surcharge rule |
| Mail Delivery, Redelivery (*Fuzaihyo*) & Forwarding (*Tensokyoku*) | Covered | `mail-deliveries-customs-duties-importing-kanto` · `/tools/mail-decoder` | Japan Post | 35 decoded Japanese envelopes/notices |
| Decoding Japanese Official Government Envelopes | Covered | `/tools/mail-decoder` | MIC / NTA / JPS | Covers pink/red/yellow warning envelopes & payment slips |
| Wareki Calendar & Japanese Government Form Filling | Covered | `/tools/form-helper` | Cabinet / MIC | Katakana name spacing, furigana, Reiwa/Heisei/Showa math |
| Annual Civic Deadlines & Statutory Calendar (`.ics`) | Covered | `/calendar` · `/calendar.ics` | Multi-Ministry | 32 annual & life-event deadlines |
| Counter-Ready Japanese Phrasebook & Flashcards | Covered | `/phrases` | Municipal | 463 bilingual counter phrases |
| Public Libraries, Ward Pools/Gyms & Municipal Services | **Missing** | — | Local Wards | **P2:** Resident-card library registration, ward sports centers, free municipal Japanese classes |
| Neighborhood Associations (*Chonaikai*) & Civic Duties | Partial | `neighborhood-disputes-noise-earthquakes-evacuation-kanto` | Local Wards | **P2:** Voluntary vs lease-bundled fees, trash-station rotation, disaster drills |
| Municipal Voting Rights & Resident Referendums | Partial | `naturalization-kika-vs-permanent-residency-kanto` | MIC | **P2:** Clarify foreign residents cannot vote in national/local elections (except select local referendum ordinances) |

### Genre 3: Housing, Renting, Buying & Building (MLIT / JHF / METI)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Rental Contracts, Deposits (*Shikikin*) & Restoration Disputes | Covered | `rental-contracts-tenant-rights-disputes-kanto` · `/tools/moveout-cost` · `/scam-check` | MLIT | 6-year wallpaper depreciation & Tokyo Rule |
| Broker Fees (Art. 46 Cap), Key Money (*Reikin*) & Guarantors | Covered | `real-estate-broker-fees-key-money-negotiation-kanto` · `/tools/movein-cost` | MLIT | Covers 0.55 vs 1.1 month brokerage cap & padded move-in fees |
| UR Apartments, Sharehouses, Monthly Mansions & Legal Minpaku | Covered | `short-term-furnished-housing-sharehouses-ur-kanto` | MLIT / UR | Zero key money/guarantor/renewal fee UR pathway |
| Moving Companies, Quotes & Cancellation Caps | Covered | `moving-companies-estimates-change-of-address-kanto` | MLIT | Standard Moving Terms 20%/30%/50% cancellation cap |
| Landlord Repairs, Mold, Pests & Noise Rights | Covered | `noise-mold-pests-landlord-repairs-rights-kanto` | MLIT / MOJ | Civil Code Art. 611 rent reduction rights |
| Mortgages, Flat 35 & Foreigner Home Loans | Covered | `mortgages-home-loans-buying-property-kanto` · `/tools/loan-finder` | JHF / FSA | Covers PR vs non-PR screening & Danshin life insurance |
| Co-Buying, Pair Loans & Gift-Tax Ownership Ratio Trap | Covered | `co-buying-pair-loans-joint-ownership-kanto` | NTA / MOJ | Avoiding accidental spousal gift tax on mismatched deed shares |
| Buying Land, Hazard Maps, Zoning & Setbacks | Covered | `buying-land-hazard-maps-ground-surveys-kanto` | MLIT | Road frontage (*setsudo*), liquefaction, ground surveys |
| Custom House (*Chumon Jutaku*) & Exterior (*Gaiko*) Contracts | Covered | `building-a-house-exterior-gaiko-kanto` · `/scam-check` | MLIT | ¥5M Construction Business License & illegal split-contract ban |
| Used Homes, *Akiya* & 1981 *Shin-Taishin* Seismic Rules | Covered | `buying-used-homes-akiya-inspections-kanto` | MLIT | Rebuilding prohibited (*saikenchiku fuka*) land trap |
| Condo (*Mansion*) Ownership, HOA Bylaws & Repair Reserves | Covered | `condo-mansion-ownership-management-kanto` | MLIT | Long-term repair reserve deficits & special assessments |
| Property Taxes (*Kotei Shisanzei*) & Title Registration | Covered | `property-taxes-registration-earthquake-insurance-kanto` | MIC / MOJ | Acquisition tax, Jan 1 ownership rule, 2024 mandatory inheritance registration |
| Home Renovations & Eco/Window Subsidies | Covered | `home-renovations-eco-subsidies-kanto` | MLIT / METI / MOE | Advanced Window Renovation subsidies |
| Solar Panels, Home Batteries & Subsidy Stacking | Covered | `solar-panels-subsidies-kanto` | METI / Tokyo / Local | Cool Net Tokyo, municipal stacking, FIT/FIP |
| Home Disaster Insurance Claims & Repair Scams | Covered | `home-disaster-insurance-claims-typhoon-earthquake-kanto` | FSA / CAA | *Risai Shomeisho* victim certificates & shady roof-claim brokers |
| Selling a House & ¥30M Capital Gains Deduction | Covered | `selling-a-house-capital-gains-30m-deduction-kanto` | NTA / MLIT | Short-term (<5y) vs long-term (>5y) capital gains rates |
| Kansai Housing Differences (*Shikibiki*, 60Hz, Kyoto Keikan) | Covered | `moving-living-kansai-osaka-kyoto-kobe` | MLIT / Local | Covered across Osaka, Kyoto & Kobe |
| Pet-Friendly Housing & Municipal Dog Registration | Covered | `pets-dogs-registration-rabies-quarantine-kanto` | MHLW / MOE | Rabies shots, mandatory microchips since 2022 |
| Housing Discrimination & Public Housing (*Toei/Koei*) | Partial | `real-estate-broker-fees-key-money-negotiation-kanto` | MLIT / Local | **P1:** Expand public housing lotteries & MLIT Safety Net Housing registry |
| Running a Legal Minpaku / Airbnb (180-Day Cap & Ward Restrictions) | Partial | `short-term-furnished-housing-sharehouses-ur-kanto` | MLIT / Local | **P2:** Expand Chuo/Shibuya/Kyoto weekday bans & fire-code costs |
| Agricultural Land (*Nochi*) Purchase Restrictions | **Missing** | — | MAFF | **P2:** Agricultural Land Act Art. 3 committee approval trap for rural *akiya* buyers |

### Genre 4: Taxes, Banking, Pensions & Finance (NTA / FSA / JPS / MIC)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Income Tax (*Kakutei Shinkoku*), Resident Tax & Asset Reporting | Covered | `taxes-kakutei-shinkoku-banking-kanto` · `/tools/take-home` · `/tools/tax-residency` · `/packets/filing-kakutei-shinkoku` | NTA / MIC | Covers FY2026 ¥1.78M ceiling, OAR (>¥50M) & Zaisan Saimu (>¥300M) |
| e-Tax on macOS / Smartphone NFC vs. IC Card Reader | **Missing** | — *(Filed: GitHub Issue **#2**)* | NTA / Digital Agency | **P0:** Practical macOS Chrome/Safari MynaPortal extension + iPhone/Android NFC filing walkthrough |
| Furusato Nozei, Medical Deductions & Overseas Dependents | Covered | `furusato-nozei-medical-deductions-gift-tax-kanto` · `/tools/take-home` | MIC / NTA | Covers 2023+ overseas dependent ¥380k remittance proof rule |
| Cross-Border Taxes, RSUs, Foreign Tax Credits & Exit Tax | Covered | `cross-border-taxes-rsus-foreign-tax-credits-kanto` | NTA | Covers NPR 5-year rule, ¥100M Exit Tax (*Kokugai Tenshutsu Kazei*) |
| Side Income, Crypto & Rental Income (¥200,000 Rule) | Covered | `side-income-crypto-rental-income-taxes-kanto` | NTA / MIC | Covers *Futsu Choshu* resident-tax privacy checkbox & crypto misc-income rates |
| Inheritance & Gift Tax (Table 1 vs. Table 2 Visas & 10-Year Rule) | Covered | `inheritance-gift-tax-rules-foreign-residents-kanto` | NTA | Unlimited taxpayer trigger on PR/Spouse/10-of-15-years |
| Qualified Invoice System (*Inboisu Seido*) & Consumption Tax | Covered | `invoice-system-consumption-tax-freelancers-kanto` | NTA | 20% special transitional rule & ¥10M threshold |
| Opening a Bank Account, Credit Cards & Cashless Payments | Covered | `opening-bank-account-credit-cards-cashless-kanto` · `/packets/opening-japanese-bank-account` | FSA | 6-month non-resident bank restriction & name-order matching |
| Credit Card Rejections & CIC / JICC / KSC Credit Bureaus | Covered | `credit-card-rejections-building-credit-history-kanto` | FSA / CIC | How to pull your own CIC report (¥500 online) |
| Currency Exchange, Overseas Remittances & AML Checks | Covered | `currency-exchange-overseas-remittances-kanto` | FSA / Customs | ¥1M cash customs declaration & Wise/Sony/SBI SWIFT compliance |
| New NISA, iDeCo & Retirement Accounts | Covered | `nisa-ideco-pensions-retirement-kanto` | FSA / MHLW | US PFIC tax trap warning for US citizens |
| Pension Lump-Sum Withdrawal vs. Totalization & 20.42% Refund | Partial | `pension-lump-sum-withdrawal-vs-totalization-kanto` | JPS / NTA | **P1:** Add country-by-country Certificate of Coverage (*Tekiyo Shomeisho*) breakdown (US/UK/EU/AU/CA) |
| Loans in Japan (House, Car, Solar, Education, Startup, Revo Trap) | Covered | `loans-in-japan-house-car-solar-foreigners-kanto` · `/tools/loan-finder` | FSA | Warns against *Ribo-barai* 15–18% revolving traps |
| Life & Earthquake Insurance Tax Deductions | Covered | `life-earthquake-insurance-tax-deductions-kanto` | NTA / FSA | Covers ¥40k/¥50k deduction caps |
| Corporate Bank Accounts, KK/GK Taxes & Director Salary | Covered | `business-bank-accounts-corporate-taxes-japan-kanto` | NTA / FSA | Covers *Teiki Dogaku Kyuyo* fixed director salary rule |
| Tax Certificates (*Nozei / Kazei Shomeisho*) at Ward Office | Covered | `/packets/getting-tax-certificates` | MIC / NTA | Required for PR, visas, loans, and daycare |
| Foreign-Bank FATCA / CRS & US FBAR / 8938 Reporting | Partial | `cross-border-taxes-rsus-foreign-tax-credits-kanto` | NTA / IRS | **P2:** Clarify Japan CRS automatic exchange vs US FATCA/FBAR obligations |
| Bankruptcy, Debt Consolidation (*Saimu Seiri*) & Loan Default | Partial | `loans-in-japan-house-car-solar-foreigners-kanto` | Courts / Houterasu | **P2:** Dedicated *Nin'i Seiri* / *Kojin Saisei* / *Jiko Hasan* consumer relief overview |

### Genre 5: Employment, Labor Law & Business (MHLW / Hello Work / METI)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Labor Law, Contracts, Paid Leave, Overtime & Dismissal | Covered | `labor-law-employment-contracts-disputes-kanto` | MHLW | Covers 36 Agreement, 5-day mandatory paid leave, Labor Standards Office (*Roki*) |
| Job Offers (*Naitei*), Probation, Non-Competes & Severance | Covered | `job-offers-probation-non-compete-severance-kanto` | MHLW | Covers *Taishoku Kansho* (voluntary resignation pressure) |
| Workplace Harassment (*Pawahara*), Maternity & Caregiver Leave | Covered | `workplace-harassment-maternity-caregiver-leave-kanto` | MHLW | Covers *Pawahara* Prevention Act & Papa-Mama Ikukyu Plus |
| Workplace & Commuting Injuries (*Rosai Hoken*) | Covered | `workplace-injury-workers-comp-rosai-kanto` | MHLW | 100% medical coverage; never use NHI for work injuries |
| Unemployment Insurance, Hello Work & Reskilling Grants | Covered | `unemployment-insurance-job-loss-reskilling-kanto` · `/packets/hello-work-unemployment` | MHLW / Hello Work | Voluntary vs involuntary wait period & *Nin'i Keizoku* health insurance |
| Freelancing (*Kojin Jigyo*), Blue Return & Starting a KK/GK | Covered | `freelancing-sole-proprietor-kk-gk-kanto` | NTA / MOJ | ¥650k e-Tax Blue Return deduction & *Kaigyo Todoke* |
| Remote Work for Foreign Employer & EOR Structures | Covered | `remote-work-foreign-employer-eor-taxes-kanto` | ISA / MHLW / NTA | Covers Permanent Establishment (PE) risk & Shakai Hoken |
| Retiring in Japan, 10-Year Pension & Nenkin Net | Covered | `retiring-in-japan-pension-claims-senior-benefits-kanto` | JPS / MHLW | Covers 10-year minimum & delayed claiming up to age 75 (+84%) |
| Freelance Protection Act (*Furiransu Shinpo*, Nov 2024+) | Partial | `freelancing-sole-proprietor-kk-gk-kanto` | FTC / MHLW | **P1:** 60-day payment deadline, written scope requirement, harassment protections |
| *Haken* (Dispatch) & *Keiyaku* (5-Year Conversion Rule) Workers | Partial | `labor-law-employment-contracts-disputes-kanto` | MHLW | **P1:** Labor Contract Act Art. 18 indefinite conversion after 5 years & 3-year dispatch cap |
| ALT / Eikaiwa Specific Traps (Gyomu Itaku Misclassification) | **Missing** | — | MHLW / ISA | **P1:** Disguised independent-contractor (*giso ukeoi*) misclassification & Shakai Hoken evasion |
| Whistleblower Protection (*Koeki Tsuho*) & Labor Tribunal (*Rodo Shinpan*) | Covered | `labor-law-employment-contracts-disputes-kanto` | CAA / Courts | 3-session fast labor tribunal at District Court |

### Genre 6: Healthcare, Insurance & Medications (MHLW / Kyokai Kenpo / PMDA)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Health Insurance (NHI vs Shakai Hoken) & High-Cost Cap (*Kogaku Ryoyohi*) | Covered | `health-insurance-high-cost-medical-kanto` | MHLW / Kyokai Kenpo | Covers monthly cap certificate (*Gendogaku Tekiyo Ninteisho*) |
| Medications, Prescriptions & ADHD Controlled Drugs | Covered | `medications-prescriptions-adhd-controlled-drugs-kanto` · `/tools/medicine-checker` | MHLW / NCD | 47 medications (Adderall banned, Vyvanse/Concerta rules, *Yunyu Kakuninsho*) |
| Annual Checkups, Dental Costs & Importing Medicine | Covered | `dentists-prescriptions-checkups-importing-medicine-kanto` | MHLW | 4-day prescription expiration rule & 30-day OTC limits |
| Finding English Doctors, Referrals & Large Hospital Surcharge | Covered | `finding-english-doctors-referrals-large-hospitals-kanto` | MHLW | ¥7,000+ *Sentei Ryoyohi* no-referral surcharge at 200+ bed hospitals |
| Medical Emergencies (`119`, `#7119`, `#8000`) & Mental Health Cost Support | Covered | `mental-health-emergencies-ambulance-kanto` | FDMA / MHLW | Free public ambulance & *Jiritsu Shien Iryo* (10% psychiatric copay) |
| Mental Health Disability Certificate (*Shogaisha Techo*) | Covered | `disability-certificate-mental-health-benefits-kanto` · `/packets/applying-mental-health-support-disability-certificate` | MHLW | Grade 1–3 tax deductions, transit discounts, 10% copay |
| Hospitalization, Surgery Consent, Guarantors & Interpreters | Covered | `hospitalization-surgery-consent-medical-interpreters-kanto` | MHLW | Private room differential (*Sagaku Bed-dai*) & medical guarantor rules |
| Chronic Illness & Intractable Disease (*Nanbyo*) Subsidies | Covered | `chronic-illness-intractable-disease-subsidies-kanto` | MHLW | Designated intractable disease monthly caps |
| Eye Care, Glasses, Contact Lenses & Hearing Aids | Covered | `eye-care-glasses-contact-lenses-hearing-aids-kanto` | MHLW | Prescription vs JINS/Zoff & municipal hearing-aid grants |
| Long-Term Care Insurance (*Kaigo Hoken*, Age 40+) | Covered | `nursing-care-insurance-age-40-disability-support-kanto` | MHLW | Mandatory starting month of 40th birthday |
| Adult Vaccinations, Shingles Subsidies & Travel Clinics | Covered | `vaccinations-flu-covid-travel-clinics-kanto` | MHLW / Local | Municipal shingles (*Taijo Hoshin*) subsidies |
| Sexual Health, Contraception, Abortion & STI Testing | Partial | `health-insurance-high-cost-medical-kanto` | MHLW | **P1:** Non-NHI pill/IUD/emergency contraception access, anonymous free municipal HIV/STI testing |
| Blood & Organ Donation Rules for Foreign Residents | **Missing** | — | MHLW / Japanese Red Cross | **P2:** UK/EU vCJD blood-donor residency restrictions & donor-card consent |

### Genre 7: Pregnancy, Family, Childcare & Education (CFA / MEXT / JASSO)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Prenatal Checkup Vouchers, Choosing a Hospital & Epidurals | Covered | `prenatal-checkups-choosing-hospital-birth-plan-kanto` | CFA / MHLW | Early booking (weeks 6–8) & *Boshi Techo* |
| Pregnancy, Childbirth Lump-Sum (¥500k), Parental Leave & Child Allowance | Covered | `pregnancy-childbirth-allowances-kanto` | CFA / MHLW | 2024+ income-cap removal & 3rd-child ¥30k/mo expansion |
| Registering a Newborn Baby & 30-Day ISA Deadline | Covered | `registering-newborn-baby-30-day-visa-kanto` · `/packets/registering-newborn-baby` | MOJ / ISA | 14-day municipal birth notice + 30-day visa acquisition |
| Licensed Daycare (*Hoikuen*) & Free Childcare Subsidies | Covered | `daycare-hoikuen-kanto` · `/packets/applying-for-daycare-hoikuen` | CFA / Local | Point system, October/November April-intake deadlines |
| Vetted Babysitters & Hourly Municipal Subsidies | Covered | `babysitters-childcare-support-kanto` | CFA / Tokyo | Tokyo ¥2,500/hr babysitter subsidy & Family Support Center |
| Sick-Child Daycare (*Byoji Hoiku*), Allergies & `#8000` | Covered | `child-safety-allergies-sick-child-care-kanto` | CFA / MHLW | Pre-registration required before child falls sick |
| Public Elementary & Junior High Schools & JSL Support | Covered | `public-schools-education-kanto` | MEXT | Free compulsory education & municipal Japanese pull-out classes |
| After-School Care (*Gakudo*), School Lunches & PTA | Covered | `after-school-care-gakudo-pta-school-lunches-kanto` | MEXT / CFA | Covers "1st-grade wall" (*Sho-ichi no Kabe*) |
| International Schools, Tuition Subsidies & Child Medical Cards | Covered | `international-schools-tuition-subsidies-pediatrics-kanto` | MEXT / Local | Free child medical cards (*Marunyu/Maruko*) & non-Article-1 status |
| Public High School Foreign Quotas, Tuition Support & JASSO | Covered | `high-school-entrance-university-scholarships-kanto` | MEXT / JASSO | Covers 2025/2026 high-school tuition-free expansion |
| Divorce, 2026 Joint Child Custody Reform & Hague Convention | Covered | `divorce-child-custody-hague-convention-kanto` | MOJ / MOFA | May 2026 Revised Civil Code joint custody + *Fujuuri Todoke* |
| Special-Needs Education (*Tokubetsu Shien*) & Child Development Centers | Partial | `public-schools-education-kanto` | MEXT / CFA | **P2:** *Ryoiku* developmental therapy vouchers & *Tsukyu* resource rooms |

### Genre 8: Mobility, Driving, Bicycles & Aviation/Drones (NPA / MLIT)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Converting a Foreign Driver's License (*Gaiten Kirikae*) — Kanto | Covered | `driving-license-conversion-car-ownership-kanto` · `/packets/converting-drivers-license` | NPA / Police | Covers JAF translation, exempt countries, 3-month rule |
| *Gaiten Kirikae* 2025/2026 Stricter Rules & Osaka Kadoma/Komyoike | **Missing** | — *(Filed: GitHub Issue **#3**)* | NPA / Osaka Police | **P0:** Expanded 50-question written test, strict residency proof (no hotel-address tourists), Kansai centers |
| Japanese License Renewal, Gold Status, Points & Zero-Tolerance DUI | Covered | `japanese-license-renewal-gold-points-tickets-kanto` | NPA | Covers Maina License integration & 0.03% BAC passenger liability |
| Buying a Used Car, *Shaken*, Parking Cert (*Shako Shomei*) & Kei Plates | Covered | `buying-used-car-shaken-taxes-parking-kanto` | MLIT / NPA | Covers 2km parking radius & mandatory *Jibaiseki* vs voluntary insurance |
| Bicycles: 2026 Blue-Ticket Fines, Mandatory Insurance & Registration | Covered | `bicycles-registration-insurance-traffic-fines-kanto` | NPA | April 2026 *Ao-Kippu* fines (phone ¥12,000, umbrella, red light) |
| Kyoto / Kansai Bicycle Impound Zones & Recovery Fees | Partial | `bicycles-registration-insurance-traffic-fines-kanto` | Kyoto/Osaka City | **P1:** Station impound yards, recovery fees (~¥2,500–¥3,500), anti-theft *Bohan Toroku* |
| Commuter Passes, IC Cards (Suica/PASMO/ICOCA), Shinkansen & ETC | Covered | `commuter-passes-ic-cards-etc-highway-tolls-kanto` | MLIT / JR | Covers ETC cards & oversized Shinkansen baggage reservation |
| International Moving & Household Goods (Customs Form C-5360) | Covered | `international-shipping-moving-household-goods-kanto` | Japan Customs | 6-month unaccompanied baggage duty exemption |
| Electric Kick Scooters (*Tokutei Kogata Gentsuki* / LUUP) Rules | Partial | `bicycles-registration-insurance-traffic-fines-kanto` | NPA / MLIT | **P1:** Age 16+, 20 km/h road vs 6 km/h green-light sidewalk mode, DUI penalties |
| Drones (`>=100g` MLIT Registration, Remote ID & 1,000m Critical Zones) | **Missing** | — | MLIT / NPA | **P1:** Mandatory DIPS 2.0 registration, DID ban, 1,000m Drone Act no-fly buffers (up to ¥500k fine / 6mo prison) |
| Motorcycles (*Gentsuki* 50cc / *Chugata* / *Ogata*) & Expressway Rules | **Missing** | — | NPA / MLIT | **P2:** 50cc 30km/h + 2-stage right turn (*Nidankai Usetsu*), 125cc+ expressway eligibility |

### Genre 9: Law, Police, Consumer Protection & Scams (NPA / CAA / Houterasu)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Police (`110` vs `#9110`), Carrying Zairyu Card & Traffic Accidents | Covered | `police-lost-property-traffic-accidents-safety-kanto` | NPA | Mandatory 24/7 Residence Card carry rule & *Shokumu Shitsumon* |
| Consumer Rights, Cooling-Off (8/20 Days) & Hotline `188` | Covered | `consumer-rights-cooling-off-leaving-japan-kanto` · `/packets/calling-consumer-hotline-188` · `/scam-check` | CAA | Interactive 11-scenario scam checker + copyable Japanese notices |
| Scam Detection, Contractor Traps & Unfair Contracts | Covered | `scam-detection-contractor-contract-traps-kanto` · `/scam-check` | CAA / MLIT | Covers door-to-door roof/solar scams & *Isshiki* estimates |
| Online Shopping Subscriptions, Dark Patterns & Gym Cancellations | Covered | `online-shopping-subscription-gym-cancellation-traps-kanto` | CAA | Amended Specified Commercial Transactions Act final-screen rules |
| Small Claims Court (*Shogaku Sosho*) & Civil Mediation | Covered | `small-claims-court-civil-mediation-disputes-kanto` | Courts / Houterasu | <= ¥600,000 1-day court procedure & Houterasu low-income legal aid |
| Domestic Violence, Stalking Protection Orders & Safe Visa Pathways | Covered | `domestic-violence-stalking-emergency-shelters-kanto` | NPA / ISA / CFA | *Shien Sochi* address secrecy & independent Long-Term Resident visa |
| Defamation Law (*Meiyo Kison*), Cyber Scams & Online Harassment | Covered | `defamation-privacy-cyber-scams-online-harassment-kanto` | MOJ / NPA | **Critical edge case:** Truth is NOT an automatic defense to criminal defamation in Japan (Penal Code Art. 230) |
| Neighborhood Disputes, Noise & Civil Mediation | Covered | `neighborhood-disputes-noise-earthquakes-evacuation-kanto` | Local / NPA | Landlord escalation before `#9110` / `110` |
| Wills, Estate Planning & Cross-Border Inheritance | Covered | `wills-estate-planning-inheritance-foreigners-kanto` | MOJ / NTA | Notarized *Kosei Shosho Yuigon* vs holographic wills |
| Criminal Arrest Rights, 23-Day Detention & Consular Access | **Missing** | — | MOJ / NPA / MOFA | **P1:** *Toban Bengoshi* (free 1st duty lawyer visit), 48h+24h+20d detention rules, right to embassy notification |
| Knives, Multi-Tools & Pepper Spray (Swords & Firearms / Minor Offenses Act) | **Missing** | — | NPA | **P1:** Zero-tolerance pocketknife/Leatherman (>6cm or any blade without lawful reason) & self-defense pepper spray arrest trap |
| Photography in Public, Portrait Rights (*Shozoken*) & Dashcams | Partial | `defamation-privacy-cyber-scams-online-harassment-kanto` | Courts / NPA | **P2:** Civil portrait-rights liability for posting identifiable faces online & prefectural nuisance ordinances |

### Genre 10: Digital Law, Copyright, Privacy & Telecoms (Bunka / PPC / MIC)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Online Defamation, Takedown Requests & Cyber Scams | Covered | `defamation-privacy-cyber-scams-online-harassment-kanto` | MIC / NPA | Provider Liability Limitation Act disclosure rules |
| Torrenting, Piracy & Copyright Act Enforcement | **Missing** | — | Agency for Cultural Affairs (`bunka.go.jp`) | **P1:** Seeding = criminal public transmission; ISP disclosure letters & settlement demands |
| *Giteki* (Technical Conformity Mark) for Imported Phones, Routers & Radios | **Missing** | — | MIC (`tele.soumu.go.jp`) | **P1:** Radio Act rules on non-Giteki foreign Wi-Fi routers, drones, walkie-talkies vs 90-day tourist roaming exemption |
| Personal Information Protection Act (APPI) & Data-Breach Rights | **Missing** | — | PPC (`ppc.go.jp`) | **P2:** Resident data deletion/disclosure rights & My Number strict handling |
| SIM Swaps, Phishing SMS (*Smishing*) & Bank Fraud Recovery | Partial | `defamation-privacy-cyber-scams-online-harassment-kanto` | NPA / FSA | **P2:** Bank Act compensation rules for unauthorized transfers |
| Electronic Signatures, *Hanko* Digitization & Cloud Contracts | **Missing** | — | Digital Agency / METI | **P2:** When e-signatures (CloudSign/DocuSign) are legally valid vs notarized real-estate/will exceptions |

### Genre 11: Customs, Pets, Agriculture & Restricted Gear (Customs / MAFF / MHLW)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Parcel Imports, ¥16,666 Duty-Free Rule & Unaccompanied Baggage | Covered | `mail-deliveries-customs-duties-importing-kanto` · `international-shipping-moving-household-goods-kanto` | Japan Customs | Leather/knitwear excluded from ¥16,666 exemption |
| Importing Prescription & OTC Medicines (*Yunyu Kakuninsho*) | Covered | `medications-prescriptions-adhd-controlled-drugs-kanto` · `/tools/medicine-checker` | MHLW | Zero-tolerance stimulants (Adderall/pseudoephedrine limits) |
| Importing Pets (180-Day Rabies Titer Test & Quarantine) | Covered | `pets-dogs-registration-rabies-quarantine-kanto` | MAFF (AQS) | Microchip → 2 rabies shots → FAVN titer → 180-day wait → 40-day advance notice |
| Prohibited Food, Meat, Fruit & Plant Imports (MAFF Quarantine) | **Missing** | — | MAFF (`maff.go.jp/aqs/`, `pps/`) | **P1:** Up to ¥3M fine / 3 years prison for bringing beef jerky, sausages, fresh fruit, or seeds |
| CBD, Hemp & 2024/2025 Zero-Tolerance THC Residual Limits | Partial | `medications-prescriptions-adhd-controlled-drugs-kanto` | MHLW (NCD) | **P1:** Dec 2024 Revised Cannabis Control Act ("use" crime + ultra-strict THC ppm limits on CBD oils/gummies) |
| Bringing Cash / Gold / Crypto Hardware Over ¥1,000,000 | **Missing** | — *(brief mention in remittances guide)* | Japan Customs | **P2:** Mandatory Customs cash declaration (>¥1M) & gold-bullion consumption tax smuggling penalties |
| Duty-Free Shopping Rules for Residents vs. Short-Term Visitors | **Missing** | — | NTA / Japan Customs | **P2:** Foreign residents CANNOT use tax-free (*Menzei*) shopping; 2026 airport-refund shift |

### Genre 12: Disasters, Emergencies, End-of-Life & Regional Expansion (FDMA / JMA / MOFA)
| Sub-Genre / Topic | Status | JapanHandbook Guide / Tool / Packet | Authority | Edge Cases & Backlog Notes |
|---|---|---|---|---|
| Earthquake Evacuation, Hazard Maps & Emergency Kit Prep | Covered | `neighborhood-disputes-noise-earthquakes-evacuation-kanto` · `utilities-garbage-sodai-gomi-disaster-prep-kanto` | JMA / FDMA / Cabinet | Covers *Shindo* seismic scale, J-Alert, 171 Disaster Message Dial |
| Death in Japan, 7-Day Notice, Cremation & Repatriation | Covered | `death-in-japan-funerals-reporting-repatriation-kanto` | MHLW / MOJ / MOFA | 7-day death registration, ¥50k–¥70k municipal funeral grant, embassy repatriation |
| Kanto Regional Hubs (10 Cities/Wards) | Covered | `/areas/{setagaya-ku,minato-ku,shibuya-ku,shinjuku-ku,meguro-ku,yokohama-shi,kawasaki-shi,kamakura-shi,saitama-shi,chiba-shi}` | Local `.lg.jp` | City Hall hours, English desks, daycare, solar, hazards |
| Kansai Regional Hubs (Osaka, Kyoto & Kobe) | Covered | `/areas/{osaka-shi,kyoto-shi,kobe-shi}` · `moving-living-kansai-osaka-kyoto-kobe` | Local `.lg.jp` | 100% live-verified + FY2026 Kyokai Kenpo rates |
| Leaving Japan Cleanly (Tax Rep, Pension, Utilities, Moving Out) | Covered | `consumer-rights-cooling-off-leaving-japan-kanto` · `/journeys/changing-jobs-or-leaving` · `/packets/moving-out-leaving-japan` | MIC / NTA / JPS | Appointing a *Nozei Kanrinin* (Tax Representative) before departure |
| Consular Registration, Overseas Voting & Embassy Services | Partial | `embassy-apostille-official-translations-kanto` | MOFA / Embassies | **P2:** Emergency passport replacement, birth CRBA, notarization |
| Heatstroke (*Netchusho*) Alerts, Typhoons & Train Suspensions (*Keikaku Unkyu*) | Partial | `home-disaster-insurance-claims-typhoon-earthquake-kanto` | JMA / MOE | **P2:** Special Heatstroke Alert, planned rail shutdowns, *Chien Shomeisho* delay slips |
| Chubu / Tokai Hub Expansion (Nagoya / Aichi — #2 Foreign Population) | **Missing** | — | Nagoya City (`city.nagoya.jp`) | **P1:** Aichi Prefecture has Japan's 2nd-largest foreign resident population |
| Kyushu Hub Expansion (Fukuoka City — Startup Visa & Tech Hub) | **Missing** | — | Fukuoka City (`city.fukuoka.lg.jp`) | **P1:** Major startup/remote-worker destination |
| Hokkaido Hub Expansion (Sapporo — Winter Heating, Snow, Kerosene Rules) | **Missing** | — | Sapporo City (`city.sapporo.jp`) | **P2:** Cold-climate plumbing freeze prevention (*Mizunuki*), studded tires, kerosene heaters |
| Okinawa Hub Expansion (Naha — Typhoons, Car Dependency, Humidity/Mold) | **Missing** | — | Naha City (`city.naha.okinawa.jp`) | **P2:** Distinct climate, typhoon prep, car-first transit |

---

## 4. Top Priority Content Backlog (Next PR Wave)

| Priority | Topic | Status / Tracking |
|---|---|---|
| **P0** | PR Revocation & Visa Renewal Scrutiny for Late Tax / NHI / Pension | Open GitHub Issue **#1** |
| **P0** | Filing e-Tax on macOS with MynaPortal NFC vs. IC Card Reader | Open GitHub Issue **#2** |
| **P0** | Foreign Driver's License Conversion (*Gaiten*) 2025/2026 Rules & Osaka Centers | Open GitHub Issue **#3** |
| **P0** | Business Manager Visa 2025/2026 Capital / Hiring / Japanese Overhaul | Partial (`business-manager-startup-visa-tokyo-kanto`) |
| **P1** | Digital Nomad Visa + Working Holiday Visa Guide | Partial / Missing |
| **P1** | Drones (`>=100g` MLIT DIPS 2.0 + 1,000m Drone Act), Knives/Multi-Tools & Torrenting/Copyright | Missing (High-Risk Edge Laws) |
| **P1** | MAFF Food/Meat/Fruit Airport Quarantine & Dec 2024 Revised Cannabis/CBD THC Rules | Missing / Partial |
| **P1** | Criminal Arrest Rights (23-Day Detention, *Toban Bengoshi*, Consular Access) | Missing |
| **P1** | Nagoya (Aichi) & Fukuoka Regional Hubs | Missing (Next Regional Expansion) |
