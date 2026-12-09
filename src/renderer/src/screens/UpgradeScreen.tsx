import { Check, RotateCcw, ShieldCheck, Wallet, X } from 'lucide-react'
import { FREE_RECOVERY_LIMIT_BYTES, formatTaka } from '../lib/plan'
import { formatBytes } from '../lib/format'

const FREE_LIMIT = formatBytes(FREE_RECOVERY_LIMIT_BYTES)

// Prices in BDT. Later these come from the backend.
const MONTHLY = 499
const YEARLY = 4499
const LIFETIME = 19999

const YEARLY_PER_MONTH = Math.round(YEARLY / 12) // ৳375
const YEARLY_SAVING = Math.round((1 - YEARLY / (MONTHLY * 12)) * 100) // 25%

interface Plan {
  id: string
  name: string
  price: number
  period: string
  /** Small line under the price, e.g. the monthly equivalent */
  note?: string
  description: string
  features: { text: string; included: boolean }[]
  cta: string
  highlight?: string
  current?: boolean
}

const PLANS: Plan[] = [
  {
    id: 'free',
    name: 'Free',
    price: 0,
    period: 'forever',
    description: `Try it out and recover up to ${FREE_LIMIT} for free.`,
    features: [
      { text: 'Unlimited quick and deep scans', included: true },
      { text: 'Preview found files', included: true },
      { text: `Recover up to ${FREE_LIMIT}`, included: true },
      { text: 'Android & iOS app', included: false },
      { text: 'Unlimited recovery', included: false }
    ],
    cta: 'Current plan',
    current: true
  },
  {
    id: 'monthly',
    name: 'Pro Monthly',
    price: MONTHLY,
    period: 'per month',
    description: 'For a one-time rescue.',
    features: [
      { text: 'Everything in Free', included: true },
      { text: 'Unlimited file recovery', included: true },
      { text: 'Use on 1 computer', included: true },
      { text: 'Android & iOS app', included: true },
      { text: 'Cancel anytime', included: true }
    ],
    cta: 'Choose Monthly'
  },
  {
    id: 'yearly',
    name: 'Pro Yearly',
    price: YEARLY,
    period: 'per year',
    note: `Just ${formatTaka(YEARLY_PER_MONTH)}/month · save ${YEARLY_SAVING}%`,
    description: 'Be ready whenever files go missing.',
    features: [
      { text: 'Everything in Free', included: true },
      { text: 'Unlimited file recovery', included: true },
      { text: 'Use on 2 computers', included: true },
      { text: 'Android & iOS app', included: true },
      { text: 'All updates included', included: true },
      { text: 'Priority email support', included: true }
    ],
    cta: 'Choose Yearly',
    highlight: 'Best value'
  },
  {
    id: 'lifetime',
    name: 'Lifetime',
    price: LIFETIME,
    period: 'once',
    note: 'One payment, no renewals',
    description: 'Pay once, recover forever.',
    features: [
      { text: 'Everything in Pro', included: true },
      { text: 'Use on 5 devices', included: true },
      { text: 'Android & iOS app', included: true },
      { text: 'All updates, forever', included: true },
      { text: 'Priority email support', included: true }
    ],
    cta: 'Get Lifetime'
  }
]

const GUARANTEES = [
  { icon: RotateCcw, text: '30-day money-back guarantee' },
  { icon: Wallet, text: 'Pay with bKash, Nagad, Rocket or card' },
  { icon: ShieldCheck, text: 'Your files never leave your computer' }
]

interface Props {
  onSignIn: () => void
}

export default function UpgradeScreen({ onSignIn }: Props): React.JSX.Element {
  return (
    <div className="screen">
      <div className="screen-scroll">
        <header className="page-header center">
          <div className="eyebrow">QuiteRecover Pro</div>
          <h1>Get your files back</h1>
          <p>Recover up to {FREE_LIMIT} for free. Choose a plan to recover everything you found.</p>
        </header>

        <div className="plan-grid">
          {PLANS.map((plan) => (
            <div
              key={plan.id}
              className={`price-card ${plan.highlight ? 'featured' : ''} ${plan.current ? 'current' : ''}`}
            >
              {plan.highlight && <div className="price-badge">{plan.highlight}</div>}
              <div className="price-name">{plan.name}</div>
              <div className="price-amount">
                {formatTaka(plan.price)}
                <span>{plan.period}</span>
              </div>
              {plan.note && <div className="price-note">{plan.note}</div>}
              <p className="muted small price-desc">{plan.description}</p>

              <ul className="price-features">
                {plan.features.map((f) => (
                  <li key={f.text} className={f.included ? '' : 'excluded'}>
                    {f.included ? <Check size={15} /> : <X size={15} />}
                    {f.text}
                  </li>
                ))}
              </ul>

              <button
                className={`btn btn-block ${plan.highlight ? 'btn-primary' : 'btn-secondary'}`}
                disabled={plan.current}
              >
                {plan.cta}
              </button>
            </div>
          ))}
        </div>

        <div className="guarantees">
          {GUARANTEES.map(({ icon: Icon, text }) => (
            <span key={text}>
              <Icon size={15} />
              {text}
            </span>
          ))}
        </div>

        <p className="muted small center-text">
          Already bought a license?{' '}
          <button className="link" onClick={onSignIn}>
            Sign in
          </button>
        </p>
      </div>
    </div>
  )
}
